//! PCM audio decoding, channel downmixing, and resampling to 16 kHz mono `f32`.

use thiserror::Error;

/// Sample rate required by `tinyasr`.
pub const TARGET_SAMPLE_RATE: u32 = tinyasr::SAMPLE_RATE;

/// Errors produced when converting raw PCM audio bytes.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum AudioError {
    #[error("unsupported sample rate: {0} Hz")]
    InvalidSampleRate(u32),
    #[error("unsupported sample width: {0} bytes (expected 1, 2, 3, or 4)")]
    UnsupportedSampleWidth(u16),
    #[error("unsupported channel count: {0} (must be >= 1)")]
    InvalidChannels(u16),
}

/// Convert raw little-endian PCM bytes into mono `f32` samples in `[-1.0, 1.0]` at 16 kHz.
pub fn pcm_to_f32_mono_16k(
    pcm: &[u8],
    rate: u32,
    width: u16,
    channels: u16,
) -> Result<Vec<f32>, AudioError> {
    if rate == 0 {
        return Err(AudioError::InvalidSampleRate(rate));
    }
    if channels == 0 {
        return Err(AudioError::InvalidChannels(channels));
    }
    if !matches!(width, 1..=4) {
        return Err(AudioError::UnsupportedSampleWidth(width));
    }

    // Fast path for Home Assistant's native 16 kHz, 16-bit signed mono PCM.
    if rate == TARGET_SAMPLE_RATE && width == 2 && channels == 1 {
        let mut out = Vec::with_capacity(pcm.len() / 2);
        for pair in pcm.chunks_exact(2) {
            let s = i16::from_le_bytes([pair[0], pair[1]]);
            out.push(f32::from(s) / 32_768.0);
        }
        return Ok(out);
    }

    let mono = decode_to_mono_f32(pcm, width, channels);
    if rate == TARGET_SAMPLE_RATE || mono.is_empty() {
        return Ok(mono);
    }

    Ok(resample_to_16k(&mono, rate))
}

fn decode_to_mono_f32(pcm: &[u8], width: u16, channels: u16) -> Vec<f32> {
    let ch = usize::from(channels);
    let w = usize::from(width);
    let frame_bytes = ch.saturating_mul(w);
    if frame_bytes == 0 {
        return Vec::new();
    }

    let inv_ch = 1.0 / (ch as f32);
    let mut out = Vec::with_capacity(pcm.len() / frame_bytes);

    for frame in pcm.chunks_exact(frame_bytes) {
        let mut sum = 0.0f32;
        for sample in frame.chunks_exact(w) {
            let v = match w {
                1 => (f32::from(sample[0]) - 128.0) / 128.0,
                2 => f32::from(i16::from_le_bytes([sample[0], sample[1]])) / 32_768.0,
                3 => {
                    let sign_ext = if sample[2] & 0x80 != 0 { 0xff } else { 0x00 };
                    let val = i32::from_le_bytes([sample[0], sample[1], sample[2], sign_ext]);
                    (val as f32) / 8_388_608.0
                }
                4 => {
                    (i32::from_le_bytes([sample[0], sample[1], sample[2], sample[3]]) as f32)
                        / 2_147_483_648.0
                }
                _ => unreachable!("width validated to 1..=4"),
            };
            sum += v;
        }
        out.push(sum * inv_ch);
    }

    out
}

/// Resample mono audio from `src_rate` to 16 kHz with box-filter pre-averaging when downsampling.
fn resample_to_16k(input: &[f32], src_rate: u32) -> Vec<f32> {
    if input.len() == 1 {
        return input.to_vec();
    }

    let ratio = f64::from(src_rate) / f64::from(TARGET_SAMPLE_RATE);
    let out_len = ((input.len() as f64) / ratio).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);

    if src_rate > TARGET_SAMPLE_RATE {
        // Simple anti-aliasing box average over the source window before linear interpolation.
        let half_win = ((ratio * 0.5).ceil() as usize).max(1);
        for i in 0..out_len {
            let center = (i as f64) * ratio;
            let c_idx = center.floor() as usize;
            let start = c_idx.saturating_sub(half_win - 1);
            let end = (c_idx + half_win).min(input.len());
            if start >= end {
                out.push(input[input.len() - 1]);
            } else {
                let sum: f32 = input[start..end].iter().sum();
                out.push(sum / ((end - start) as f32));
            }
        }
    } else {
        for i in 0..out_len {
            let pos = (i as f64) * ratio;
            let idx = pos.floor() as usize;
            if idx + 1 >= input.len() {
                out.push(input[input.len() - 1]);
            } else {
                let frac = (pos - (idx as f64)) as f32;
                out.push(input[idx] + (input[idx + 1] - input[idx]) * frac);
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_16k_i16_mono_fast_path() {
        let samples: [i16; 4] = [0, 16384, -32768, 32767];
        let mut bytes = Vec::new();
        for s in samples {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        let out = pcm_to_f32_mono_16k(&bytes, 16_000, 2, 1).expect("convert");
        assert_eq!(out.len(), 4);
        assert!((out[0] - 0.0).abs() < 1e-6);
        assert!((out[1] - 0.5).abs() < 1e-6);
        assert!((out[2] + 1.0).abs() < 1e-6);
        assert!((out[3] - (32767.0 / 32768.0)).abs() < 1e-6);
    }

    #[test]
    fn downmixes_stereo_and_resamples_48k_to_16k() {
        let frames = 480;
        let mut bytes = Vec::with_capacity(frames * 4);
        for _ in 0..frames {
            bytes.extend_from_slice(&16384i16.to_le_bytes());
            bytes.extend_from_slice(&0i16.to_le_bytes());
        }
        let out = pcm_to_f32_mono_16k(&bytes, 48_000, 2, 2).expect("convert");
        assert_eq!(out.len(), 160);
        for s in out {
            assert!((s - 0.25).abs() < 1e-4, "expected 0.25, got {s}");
        }
    }

    #[test]
    fn supports_8_24_and_32_bit_samples() {
        let u8_pcm = [128u8, 255u8, 0u8];
        let out8 = pcm_to_f32_mono_16k(&u8_pcm, 16_000, 1, 1).expect("8-bit");
        assert!((out8[0] - 0.0).abs() < 1e-6);
        assert!(out8[1] > 0.99);
        assert!((out8[2] + 1.0).abs() < 1e-6);

        let i24_pcm = [0x00u8, 0x00, 0x40, 0x00, 0x00, 0xc0];
        let out24 = pcm_to_f32_mono_16k(&i24_pcm, 16_000, 3, 1).expect("24-bit");
        assert!((out24[0] - 0.5).abs() < 1e-6);
        assert!((out24[1] + 0.5).abs() < 1e-6);

        let mut i32_pcm = Vec::new();
        i32_pcm.extend_from_slice(&1_073_741_824i32.to_le_bytes());
        let out32 = pcm_to_f32_mono_16k(&i32_pcm, 16_000, 4, 1).expect("32-bit");
        assert!((out32[0] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn rejects_invalid_formats() {
        assert_eq!(
            pcm_to_f32_mono_16k(&[], 0, 2, 1),
            Err(AudioError::InvalidSampleRate(0))
        );
        assert_eq!(
            pcm_to_f32_mono_16k(&[], 16_000, 5, 1),
            Err(AudioError::UnsupportedSampleWidth(5))
        );
        assert_eq!(
            pcm_to_f32_mono_16k(&[], 16_000, 2, 0),
            Err(AudioError::InvalidChannels(0))
        );
    }
}
