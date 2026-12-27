//! Wyoming Protocol wire framing, typed event models, and TCP healthcheck helper.

use std::net::SocketAddr;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader,
};
use tokio::net::TcpStream;

/// Protocol version advertised in outbound event headers (matches Home Assistant's Wyoming version).
pub const WYOMING_VERSION: &str = "1.11.0";
/// Maximum allowed header line length (1 MiB).
const MAX_HEADER_BYTES: usize = 1024 * 1024;
/// Maximum allowed supplemental JSON data block length (16 MiB).
const MAX_DATA_BYTES: usize = 16 * 1024 * 1024;
/// Maximum allowed binary payload length per event (64 MiB).
const MAX_PAYLOAD_BYTES: usize = 64 * 1024 * 1024;

/// Errors produced while reading, writing, or validating Wyoming events.
#[derive(Debug, Error)]
pub enum WyomingError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid JSON in event: {0}")]
    Json(#[from] serde_json::Error),
    #[error("header line exceeds maximum length of {MAX_HEADER_BYTES} bytes")]
    HeaderTooLarge,
    #[error("data block length {0} exceeds maximum of {MAX_DATA_BYTES} bytes")]
    DataTooLarge(usize),
    #[error("payload length {0} exceeds maximum of {MAX_PAYLOAD_BYTES} bytes")]
    PayloadTooLarge(usize),
    #[error("unexpected EOF while reading {0} bytes")]
    UnexpectedEof(usize),
    #[error("missing required 'type' field in Wyoming header")]
    MissingEventType,
    #[error("event header must be a JSON object")]
    InvalidHeaderType,
    #[error("supplemental data block must be a JSON object")]
    InvalidDataType,
    #[error("healthcheck failed: {0}")]
    HealthcheckFailed(String),
}

/// Decoded raw Wyoming event frame.
#[derive(Debug, Clone, PartialEq)]
pub struct RawEvent {
    pub event_type: String,
    pub data: Map<String, Value>,
    pub payload: Vec<u8>,
}

impl RawEvent {
    /// Construct an event with no data fields and no payload.
    #[must_use]
    pub fn empty(event_type: impl Into<String>) -> Self {
        Self {
            event_type: event_type.into(),
            data: Map::new(),
            payload: Vec::new(),
        }
    }

    /// Construct an event from a serializable data struct and optional binary payload.
    pub fn from_data<T: Serialize>(
        event_type: impl Into<String>,
        value: &T,
        payload: Vec<u8>,
    ) -> Result<Self, WyomingError> {
        let json = serde_json::to_value(value)?;
        let data = match json {
            Value::Object(map) => map,
            _ => return Err(WyomingError::InvalidDataType),
        };
        Ok(Self {
            event_type: event_type.into(),
            data,
            payload,
        })
    }

    /// Deserialize the event's `data` map into a typed struct.
    pub fn parse_data<T: for<'de> Deserialize<'de>>(&self) -> Result<T, WyomingError> {
        serde_json::from_value(Value::Object(self.data.clone())).map_err(WyomingError::from)
    }
}

/// Read a single Wyoming event from an async buffered reader.
/// Returns `Ok(None)` on clean EOF before a header line begins.
pub async fn read_event<R: AsyncBufRead + Unpin>(
    reader: &mut R,
) -> Result<Option<RawEvent>, WyomingError> {
    let mut line = Vec::new();
    let n = read_line_limited(reader, &mut line, MAX_HEADER_BYTES).await?;
    if n == 0 {
        return Ok(None);
    }

    let header: Value = serde_json::from_slice(&line)?;
    let Value::Object(mut header_map) = header else {
        return Err(WyomingError::InvalidHeaderType);
    };

    let event_type = header_map
        .remove("type")
        .and_then(|v| v.as_str().map(str::to_owned))
        .ok_or(WyomingError::MissingEventType)?;

    let mut data = match header_map.remove("data") {
        Some(Value::Object(map)) => map,
        Some(Value::Null) | None => Map::new(),
        Some(_) => return Err(WyomingError::InvalidDataType),
    };

    if let Some(len_val) = header_map.remove("data_length") {
        let data_len = parse_length(&len_val, MAX_DATA_BYTES, WyomingError::DataTooLarge)?;
        if data_len > 0 {
            let mut buf = vec![0u8; data_len];
            reader.read_exact(&mut buf).await.map_err(|e| {
                if e.kind() == std::io::ErrorKind::UnexpectedEof {
                    WyomingError::UnexpectedEof(data_len)
                } else {
                    WyomingError::Io(e)
                }
            })?;
            let extra: Value = serde_json::from_slice(&buf)?;
            let Value::Object(extra_map) = extra else {
                return Err(WyomingError::InvalidDataType);
            };
            data.extend(extra_map);
        }
    }

    let payload = if let Some(len_val) = header_map.remove("payload_length") {
        let payload_len = parse_length(&len_val, MAX_PAYLOAD_BYTES, WyomingError::PayloadTooLarge)?;
        if payload_len > 0 {
            let mut buf = vec![0u8; payload_len];
            reader.read_exact(&mut buf).await.map_err(|e| {
                if e.kind() == std::io::ErrorKind::UnexpectedEof {
                    WyomingError::UnexpectedEof(payload_len)
                } else {
                    WyomingError::Io(e)
                }
            })?;
            buf
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    Ok(Some(RawEvent {
        event_type,
        data,
        payload,
    }))
}

/// Write a single Wyoming event to an async writer using standard JSONL + length framing.
pub async fn write_event<W: AsyncWrite + Unpin>(
    writer: &mut W,
    event: &RawEvent,
) -> Result<(), WyomingError> {
    let data_bytes = if event.data.is_empty() {
        None
    } else {
        Some(serde_json::to_vec(&Value::Object(event.data.clone()))?)
    };

    let mut header = Map::new();
    header.insert("type".to_owned(), Value::String(event.event_type.clone()));
    header.insert(
        "version".to_owned(),
        Value::String(WYOMING_VERSION.to_owned()),
    );
    if let Some(ref bytes) = data_bytes {
        header.insert("data_length".to_owned(), Value::from(bytes.len()));
    }
    if !event.payload.is_empty() {
        header.insert(
            "payload_length".to_owned(),
            Value::from(event.payload.len()),
        );
    }

    let mut line = serde_json::to_vec(&Value::Object(header))?;
    line.push(b'\n');

    writer.write_all(&line).await?;
    if let Some(ref bytes) = data_bytes {
        writer.write_all(bytes).await?;
    }
    if !event.payload.is_empty() {
        writer.write_all(&event.payload).await?;
    }
    writer.flush().await?;
    Ok(())
}

async fn read_line_limited<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    max_len: usize,
) -> Result<usize, WyomingError> {
    let mut total = 0usize;
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return Ok(total);
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if total.saturating_add(take) > max_len {
                return Err(WyomingError::HeaderTooLarge);
            }
            buf.extend_from_slice(&available[..take]);
            reader.consume(take);
            return Ok(total + take);
        }
        let len = available.len();
        if total.saturating_add(len) > max_len {
            return Err(WyomingError::HeaderTooLarge);
        }
        buf.extend_from_slice(available);
        reader.consume(len);
        total += len;
    }
}

fn parse_length<F>(val: &Value, max: usize, too_large: F) -> Result<usize, WyomingError>
where
    F: FnOnce(usize) -> WyomingError,
{
    if val.is_null() {
        return Ok(0);
    }
    let raw = val.as_u64().ok_or(WyomingError::InvalidHeaderType)?;
    let Ok(len) = usize::try_from(raw) else {
        return Err(too_large(usize::MAX));
    };
    if len > max {
        return Err(too_large(len));
    }
    Ok(len)
}

/// Attribution metadata used in Wyoming `info` responses.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Attribution {
    pub name: String,
    pub url: String,
}

/// Advertised ASR model entry inside [`AsrProgram`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AsrModel {
    pub name: String,
    pub attribution: Attribution,
    pub installed: bool,
    pub description: Option<String>,
    pub version: Option<String>,
    pub languages: Vec<String>,
}

/// Advertised ASR program entry inside [`Info`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AsrProgram {
    pub name: String,
    pub attribution: Attribution,
    pub installed: bool,
    pub description: Option<String>,
    pub version: Option<String>,
    pub models: Vec<AsrModel>,
    pub supports_transcript_streaming: bool,
    pub requires_external_vad: bool,
    pub prefers_auto_gain_enabled: bool,
    pub prefers_noise_reduction_enabled: bool,
}

/// Wyoming `info` response event payload.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Info {
    #[serde(default)]
    pub asr: Vec<AsrProgram>,
    #[serde(default)]
    pub tts: Vec<Value>,
    #[serde(default)]
    pub handle: Vec<Value>,
    #[serde(default)]
    pub intent: Vec<Value>,
    #[serde(default)]
    pub wake: Vec<Value>,
    #[serde(default)]
    pub mic: Vec<Value>,
    #[serde(default)]
    pub snd: Vec<Value>,
}

impl Info {
    /// Convert to a raw `info` Wyoming event.
    pub fn to_event(&self) -> Result<RawEvent, WyomingError> {
        RawEvent::from_data("info", self, Vec::new())
    }
}

/// Wyoming `select-program` event payload.
#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct SelectProgram {
    pub name: String,
}

/// Wyoming `transcribe` event payload.
#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct Transcribe {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vad_sensitivity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript_names: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript_terms: Option<Vec<String>>,
}

/// Wyoming `audio-start` event payload.
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
pub struct AudioStart {
    pub rate: u32,
    pub width: u16,
    pub channels: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<u64>,
}

/// Wyoming `audio-chunk` event metadata payload.
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
pub struct AudioChunk {
    pub rate: u32,
    pub width: u16,
    pub channels: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<u64>,
}

/// Wyoming `transcript` event payload.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Transcript {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<Value>,
}

impl Transcript {
    /// Convert to a raw `transcript` Wyoming event.
    pub fn to_event(&self) -> Result<RawEvent, WyomingError> {
        RawEvent::from_data("transcript", self, Vec::new())
    }
}

/// Wyoming `transcript-start` event payload.
#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct TranscriptStart {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<Value>,
}

impl TranscriptStart {
    /// Convert to a raw `transcript-start` Wyoming event.
    pub fn to_event(&self) -> Result<RawEvent, WyomingError> {
        RawEvent::from_data("transcript-start", self, Vec::new())
    }
}

/// Wyoming `transcript-chunk` event payload (each chunk replaces the previous text).
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TranscriptChunk {
    pub text: String,
}

impl TranscriptChunk {
    /// Convert to a raw `transcript-chunk` Wyoming event.
    pub fn to_event(&self) -> Result<RawEvent, WyomingError> {
        RawEvent::from_data("transcript-chunk", self, Vec::new())
    }
}

/// Build a raw `transcript-stop` event.
#[must_use]
pub fn transcript_stop_event() -> RawEvent {
    RawEvent::empty("transcript-stop")
}

/// Wyoming `error` event payload.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ErrorEvent {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

impl ErrorEvent {
    /// Convert to a raw `error` Wyoming event.
    pub fn to_event(&self) -> Result<RawEvent, WyomingError> {
        RawEvent::from_data("error", self, Vec::new())
    }
}

/// Perform a TCP Wyoming `describe` -> `info` healthcheck verifying `tinyasr` is installed.
pub async fn healthcheck(addr: SocketAddr) -> Result<(), WyomingError> {
    tokio::time::timeout(Duration::from_secs(3), async {
        let stream = TcpStream::connect(addr).await?;
        let (read_half, mut write_half) = stream.into_split();
        let mut reader = BufReader::new(read_half);

        write_event(&mut write_half, &RawEvent::empty("describe")).await?;
        let resp = read_event(&mut reader).await?.ok_or_else(|| {
            WyomingError::HealthcheckFailed("connection closed before info".to_owned())
        })?;
        if resp.event_type != "info" {
            return Err(WyomingError::HealthcheckFailed(format!(
                "expected 'info' event, got '{}'",
                resp.event_type
            )));
        }
        let info: Info = resp.parse_data()?;
        let ready = info.asr.iter().any(|p| p.name == "tinyasr" && p.installed);
        if !ready {
            return Err(WyomingError::HealthcheckFailed(
                "installed 'tinyasr' ASR program not present in info".to_owned(),
            ));
        }
        Ok(())
    })
    .await
    .map_err(|_| WyomingError::HealthcheckFailed(format!("timed out connecting to {addr}")))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[tokio::test]
    async fn round_trips_event_with_data_and_payload() {
        let payload = vec![1u8, 2, 3, 4, 255];
        let original = RawEvent::from_data(
            "audio-chunk",
            &AudioChunk {
                rate: 16_000,
                width: 2,
                channels: 1,
                timestamp: Some(42),
            },
            payload.clone(),
        )
        .expect("encode event");

        let mut wire = Vec::new();
        write_event(&mut wire, &original).await.expect("write");

        let mut reader = BufReader::new(Cursor::new(wire));
        let decoded = read_event(&mut reader)
            .await
            .expect("read ok")
            .expect("some event");
        assert_eq!(decoded, original);
    }

    #[tokio::test]
    async fn merges_inline_and_external_data_blocks() {
        let extra = br#"{"language":"en-US"}"#;
        let header = format!(
            "{{\"type\":\"transcribe\",\"data\":{{\"name\":\"tinyasr\"}},\"data_length\":{}}}\n",
            extra.len()
        );
        let mut wire = header.into_bytes();
        wire.extend_from_slice(extra);

        let mut reader = BufReader::new(Cursor::new(wire));
        let ev = read_event(&mut reader)
            .await
            .expect("read ok")
            .expect("some event");
        let parsed: Transcribe = ev.parse_data().expect("parse transcribe");
        assert_eq!(parsed.name.as_deref(), Some("tinyasr"));
        assert_eq!(parsed.language.as_deref(), Some("en-US"));
    }

    #[tokio::test]
    async fn rejects_malformed_and_oversized_frames() {
        let bad = b"not json\n";
        let mut reader = BufReader::new(Cursor::new(&bad[..]));
        assert!(read_event(&mut reader).await.is_err());

        let huge_payload = format!(
            "{{\"type\":\"audio-chunk\",\"payload_length\":{}}}\n",
            MAX_PAYLOAD_BYTES + 1
        );
        let mut reader = BufReader::new(Cursor::new(huge_payload.into_bytes()));
        assert!(matches!(
            read_event(&mut reader).await,
            Err(WyomingError::PayloadTooLarge(_))
        ));

        let empty = b"";
        let mut reader = BufReader::new(Cursor::new(&empty[..]));
        assert_eq!(read_event(&mut reader).await.unwrap(), None);
    }
}
