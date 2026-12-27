//! Async TCP server speaking the Wyoming Protocol for Home Assistant STT pipelines.

use std::sync::Arc;

use tokio::io::BufReader;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use crate::audio::{TARGET_SAMPLE_RATE, pcm_to_f32_mono_16k};
use crate::engine::{StreamUpdate, StreamingHandle, TranscribeRequest, TranscriberEngine};
use crate::wyoming::{
    AudioChunk, AudioStart, ErrorEvent, SelectProgram, Transcribe, Transcript, TranscriptChunk,
    TranscriptStart, read_event, transcript_stop_event, write_event,
};

/// Safety limit on buffered audio per utterance in batch mode (600 seconds at 16 kHz = 38.4 MB).
const MAX_UTTERANCE_SAMPLES: usize = 600 * TARGET_SAMPLE_RATE as usize;

/// Run the Wyoming TCP accept loop until `shutdown` is cancelled, draining active connections.
pub async fn run_server(
    listener: TcpListener,
    engine: Arc<dyn TranscriberEngine>,
    shutdown: CancellationToken,
) -> Result<(), std::io::Error> {
    let mut connections = JoinSet::new();
    let local_addr = listener.local_addr()?;
    info!(addr = %local_addr, "Wyoming TinyASR server listening");

    loop {
        tokio::select! {
            () = shutdown.cancelled() => {
                info!("shutdown requested; stopping listener");
                break;
            }
            accept_res = listener.accept() => {
                match accept_res {
                    Ok((stream, peer_addr)) => {
                        let engine = Arc::clone(&engine);
                        let conn_shutdown = shutdown.clone();
                        connections.spawn(async move {
                            if let Err(err) = handle_connection(stream, engine, conn_shutdown).await {
                                warn!(peer = %peer_addr, error = %err, "connection error");
                            }
                        });
                    }
                    Err(err) => {
                        warn!(error = %err, "failed to accept TCP connection");
                    }
                }
            }
            Some(join_res) = connections.join_next(), if !connections.is_empty() => {
                if let Err(err) = join_res {
                    warn!(error = %err, "connection task panicked");
                }
            }
        }
    }

    while let Some(join_res) = connections.join_next().await {
        if let Err(err) = join_res {
            warn!(error = %err, "connection task panicked during shutdown");
        }
    }

    Ok(())
}

struct UtteranceState {
    request: Option<TranscribeRequest>,
    audio_samples: Vec<f32>,
    streaming: Option<StreamingHandle>,
    stream_started: bool,
    stream_errored: bool,
    fallback_to_batch: bool,
    finished: bool,
    truncated_warned: bool,
}

impl UtteranceState {
    fn new() -> Self {
        Self {
            request: None,
            audio_samples: Vec::new(),
            streaming: None,
            stream_started: false,
            stream_errored: false,
            fallback_to_batch: false,
            finished: false,
            truncated_warned: false,
        }
    }

    fn reset(&mut self) {
        self.request = None;
        self.audio_samples.clear();
        self.streaming = None;
        self.stream_started = false;
        self.stream_errored = false;
        self.fallback_to_batch = false;
        self.finished = false;
        self.truncated_warned = false;
    }

    fn push_samples(&mut self, samples: &[f32]) {
        let remaining = MAX_UTTERANCE_SAMPLES.saturating_sub(self.audio_samples.len());
        if remaining == 0 {
            if !self.truncated_warned {
                warn!(
                    max_seconds = MAX_UTTERANCE_SAMPLES / TARGET_SAMPLE_RATE as usize,
                    "utterance exceeded maximum buffered duration; dropping extra audio"
                );
                self.truncated_warned = true;
            }
            return;
        }
        let take = samples.len().min(remaining);
        self.audio_samples.extend_from_slice(&samples[..take]);
    }
}

async fn handle_connection(
    stream: TcpStream,
    engine: Arc<dyn TranscriberEngine>,
    shutdown: CancellationToken,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let _ = stream.set_nodelay(true);
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    let mut state = UtteranceState::new();

    loop {
        let maybe_event = tokio::select! {
            () = shutdown.cancelled() => return Ok(()),
            res = read_event(&mut reader) => res?,
        };

        let Some(event) = maybe_event else {
            return Ok(());
        };

        match event.event_type.as_str() {
            "describe" => {
                let info_ev = engine.wyoming_info().to_event()?;
                write_event(&mut write_half, &info_ev).await?;
            }
            "select-program" => {
                if let Ok(sel) = event.parse_data::<SelectProgram>() {
                    if sel.name != "tinyasr" {
                        let err = ErrorEvent {
                            text: format!("unknown ASR program '{}'", sel.name),
                            code: Some("unknown_program".to_owned()),
                        }
                        .to_event()?;
                        write_event(&mut write_half, &err).await?;
                    }
                }
            }
            "transcribe" => {
                let req = match event.parse_data::<Transcribe>() {
                    Ok(t) => t,
                    Err(err) => {
                        let ev = ErrorEvent {
                            text: format!("invalid transcribe event: {err}"),
                            code: Some("invalid_event".to_owned()),
                        }
                        .to_event()?;
                        write_event(&mut write_half, &ev).await?;
                        continue;
                    }
                };
                state.reset();
                let mut phrases = Vec::new();
                if let Some(names) = req.transcript_names {
                    phrases.extend(names);
                }
                if let Some(terms) = req.transcript_terms {
                    phrases.extend(terms);
                }
                state.request = Some(TranscribeRequest {
                    language: req.language,
                    context_phrases: phrases,
                });
            }
            "audio-start" => {
                if let Ok(start) = event.parse_data::<AudioStart>() {
                    debug!(
                        rate = start.rate,
                        width = start.width,
                        channels = start.channels,
                        "audio stream started"
                    );
                }
                state.audio_samples.clear();
                state.streaming = None;
                state.stream_started = false;
                state.stream_errored = false;
                state.fallback_to_batch = false;
                state.finished = false;
                state.truncated_warned = false;
            }
            "audio-chunk" => {
                if state.finished {
                    continue;
                }
                let chunk = match event.parse_data::<AudioChunk>() {
                    Ok(c) => c,
                    Err(err) => {
                        let ev = ErrorEvent {
                            text: format!("invalid audio-chunk metadata: {err}"),
                            code: Some("invalid_audio".to_owned()),
                        }
                        .to_event()?;
                        write_event(&mut write_half, &ev).await?;
                        state.finished = true;
                        continue;
                    }
                };

                let samples = match pcm_to_f32_mono_16k(
                    &event.payload,
                    chunk.rate,
                    chunk.width,
                    chunk.channels,
                ) {
                    Ok(s) => s,
                    Err(err) => {
                        let ev = ErrorEvent {
                            text: format!("unsupported audio format: {err}"),
                            code: Some("unsupported_audio".to_owned()),
                        }
                        .to_event()?;
                        write_event(&mut write_half, &ev).await?;
                        state.finished = true;
                        continue;
                    }
                };

                if engine.supports_streaming()
                    && !state.fallback_to_batch
                    && state.streaming.is_none()
                {
                    let req = state.request.clone().unwrap_or_default();
                    match engine.start_streaming(req).await {
                        Ok(Some(handle)) => {
                            state.streaming = Some(handle);
                            let start_ev = TranscriptStart {
                                language: state.request.as_ref().and_then(|r| r.language.clone()),
                                context: None,
                            }
                            .to_event()?;
                            write_event(&mut write_half, &start_ev).await?;
                            state.stream_started = true;
                        }
                        Ok(None) => {
                            state.fallback_to_batch = true;
                        }
                        Err(err) => {
                            warn!(error = %err, "failed to start streaming session; sending error");
                            let ev = ErrorEvent {
                                text: err.to_string(),
                                code: Some("engine_error".to_owned()),
                            }
                            .to_event()?;
                            write_event(&mut write_half, &ev).await?;
                            state.stream_errored = true;
                            state.finished = true;
                            continue;
                        }
                    }
                }

                if let Some(ref mut handle) = state.streaming {
                    if handle.audio_tx.send(samples).await.is_err() {
                        state.finished = true;
                        continue;
                    }
                    drain_partial_updates(handle, &mut write_half).await?;
                } else {
                    state.push_samples(&samples);
                }
            }
            "audio-stop" => {
                if state.finished {
                    state.reset();
                    continue;
                }
                state.finished = true;

                if let Some(handle) = state.streaming.take() {
                    finish_streaming_utterance(handle, &mut write_half).await?;
                } else {
                    let req = state.request.clone().unwrap_or_default();
                    let samples = std::mem::take(&mut state.audio_samples);
                    match engine.transcribe_batch(samples, req).await {
                        Ok(res) => {
                            info!(
                                language = res.language.as_deref().unwrap_or("unknown"),
                                chars = res.text.len(),
                                "transcription complete"
                            );
                            debug!(text = %res.text, "transcript text");
                            let ev = Transcript {
                                text: res.text,
                                language: res.language,
                                context: None,
                            }
                            .to_event()?;
                            write_event(&mut write_half, &ev).await?;
                        }
                        Err(err) => {
                            warn!(error = %err, "transcription failed");
                            let ev = ErrorEvent {
                                text: err.to_string(),
                                code: Some("transcription_error".to_owned()),
                            }
                            .to_event()?;
                            write_event(&mut write_half, &ev).await?;
                        }
                    }
                }

                state.reset();
            }
            other => {
                debug!(event_type = other, "ignoring unrecognized Wyoming event");
            }
        }
    }
}

async fn drain_partial_updates<W: tokio::io::AsyncWrite + Unpin>(
    handle: &mut StreamingHandle,
    writer: &mut W,
) -> Result<(), crate::wyoming::WyomingError> {
    while let Ok(update) = handle.updates_rx.try_recv() {
        if let StreamUpdate::Partial(text) = update {
            let chunk = TranscriptChunk { text }.to_event()?;
            write_event(writer, &chunk).await?;
        }
    }
    Ok(())
}

async fn finish_streaming_utterance<W: tokio::io::AsyncWrite + Unpin>(
    mut handle: StreamingHandle,
    writer: &mut W,
) -> Result<(), crate::wyoming::WyomingError> {
    let _ = handle.finish_tx.send(());
    drop(handle.audio_tx);

    let mut final_result = None;
    let mut err_msg = None;

    while let Some(update) = handle.updates_rx.recv().await {
        match update {
            StreamUpdate::Partial(text) => {
                let chunk = TranscriptChunk { text }.to_event()?;
                write_event(writer, &chunk).await?;
            }
            StreamUpdate::Final(res) => {
                final_result = Some(res);
            }
            StreamUpdate::Error(msg) => {
                err_msg = Some(msg);
            }
        }
    }

    write_event(writer, &transcript_stop_event()).await?;

    if let Some(msg) = err_msg {
        let ev = ErrorEvent {
            text: msg,
            code: Some("transcription_error".to_owned()),
        }
        .to_event()?;
        write_event(writer, &ev).await?;
        return Ok(());
    }

    let res = final_result.unwrap_or_else(|| crate::engine::TranscribeResult {
        text: String::new(),
        language: None,
    });
    info!(
        language = res.language.as_deref().unwrap_or("unknown"),
        chars = res.text.len(),
        "streaming transcription complete"
    );
    let ev = Transcript {
        text: res.text,
        language: res.language,
        context: None,
    }
    .to_event()?;
    write_event(writer, &ev).await
}
