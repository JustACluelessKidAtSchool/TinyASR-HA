//! End-to-end TCP integration tests for the Wyoming protocol server using a deterministic mock engine.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use tokio::io::BufReader;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use tinyasr_wyoming::engine::{
    EngineError, StreamUpdate, StreamingHandle, TranscribeRequest, TranscribeResult,
    TranscriberEngine,
};
use tinyasr_wyoming::server::run_server;
use tinyasr_wyoming::wyoming::{
    AsrModel, AsrProgram, Attribution, AudioChunk, AudioStart, Info, RawEvent, Transcribe,
    Transcript, healthcheck, read_event, write_event,
};

struct MockEngine {
    streaming: bool,
    fail_next: bool,
    recorded_reqs: Arc<Mutex<Vec<(TranscribeRequest, usize)>>>,
}

impl MockEngine {
    fn new(streaming: bool, fail_next: bool) -> Self {
        Self {
            streaming,
            fail_next,
            recorded_reqs: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

impl TranscriberEngine for MockEngine {
    fn wyoming_info(&self) -> Info {
        Info {
            asr: vec![AsrProgram {
                name: "tinyasr".to_owned(),
                attribution: Attribution {
                    name: "Telegram TinyASR".to_owned(),
                    url: "https://github.com/dkaraush/tinyasr".to_owned(),
                },
                installed: true,
                description: Some("Mock TinyASR".to_owned()),
                version: Some("0.1.0".to_owned()),
                models: vec![AsrModel {
                    name: "en-ru-uk".to_owned(),
                    attribution: Attribution {
                        name: "TelegramMessenger".to_owned(),
                        url: "https://huggingface.co/TelegramMessenger/TinyASR".to_owned(),
                    },
                    installed: true,
                    description: Some("Mock pack".to_owned()),
                    version: Some("10".to_owned()),
                    languages: vec!["en".to_owned(), "ru".to_owned(), "uk".to_owned()],
                }],
                supports_transcript_streaming: self.streaming,
                requires_external_vad: true,
                prefers_auto_gain_enabled: true,
                prefers_noise_reduction_enabled: true,
            }],
            ..Info::default()
        }
    }

    fn supports_streaming(&self) -> bool {
        self.streaming
    }

    fn transcribe_batch<'a>(
        &'a self,
        pcm_16k: Vec<f32>,
        req: TranscribeRequest,
    ) -> Pin<Box<dyn Future<Output = Result<TranscribeResult, EngineError>> + Send + 'a>> {
        let len = pcm_16k.len();
        let recorded = Arc::clone(&self.recorded_reqs);
        let fail = self.fail_next;
        Box::pin(async move {
            recorded.lock().unwrap().push((req.clone(), len));
            if fail {
                return Err(EngineError::Recognition("synthetic failure".to_owned()));
            }
            Ok(TranscribeResult {
                text: format!("samples:{len}"),
                language: req.language.or_else(|| Some("en".to_owned())),
            })
        })
    }

    fn start_streaming<'a>(
        &'a self,
        req: TranscribeRequest,
    ) -> Pin<Box<dyn Future<Output = Result<Option<StreamingHandle>, EngineError>> + Send + 'a>>
    {
        if !self.streaming {
            return Box::pin(async { Ok(None) });
        }
        let recorded = Arc::clone(&self.recorded_reqs);
        Box::pin(async move {
            let (audio_tx, mut audio_rx) = mpsc::channel::<Vec<f32>>(16);
            let (finish_tx, _finish_rx) = tokio::sync::oneshot::channel::<()>();
            let (updates_tx, updates_rx) = mpsc::channel::<StreamUpdate>(16);

            tokio::spawn(async move {
                let mut total = 0usize;
                while let Some(chunk) = audio_rx.recv().await {
                    total += chunk.len();
                    let _ = updates_tx
                        .send(StreamUpdate::Partial(format!("partial:{total}")))
                        .await;
                }
                recorded.lock().unwrap().push((req.clone(), total));
                let _ = updates_tx
                    .send(StreamUpdate::Final(TranscribeResult {
                        text: format!("final:{total}"),
                        language: req.language.or_else(|| Some("en".to_owned())),
                    }))
                    .await;
            });

            Ok(Some(StreamingHandle {
                audio_tx,
                finish_tx,
                updates_rx,
            }))
        })
    }
}

async fn spawn_server(
    engine: Arc<MockEngine>,
) -> (
    std::net::SocketAddr,
    CancellationToken,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    let shutdown = CancellationToken::new();
    let token = shutdown.clone();
    let handle = tokio::spawn(async move {
        run_server(listener, engine, token)
            .await
            .expect("server ok");
    });
    (addr, shutdown, handle)
}

#[tokio::test]
async fn describe_healthcheck_and_batch_flow() {
    let engine = Arc::new(MockEngine::new(false, false));
    let recorded = Arc::clone(&engine.recorded_reqs);
    let (addr, shutdown, task) = spawn_server(engine).await;

    healthcheck(addr).await.expect("healthcheck should succeed");

    let stream = TcpStream::connect(addr).await.expect("connect");
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);

    // 1. Describe -> Info
    write_event(&mut write_half, &RawEvent::empty("describe"))
        .await
        .unwrap();
    let info_ev = read_event(&mut reader).await.unwrap().unwrap();
    assert_eq!(info_ev.event_type, "info");
    let info: Info = info_ev.parse_data().unwrap();
    assert_eq!(info.asr[0].name, "tinyasr");
    assert!(info.asr[0].installed);
    assert!(info.asr[0].requires_external_vad);
    assert!(!info.asr[0].supports_transcript_streaming);

    // 2. Full batch transcription with context biasing
    let tr = RawEvent::from_data(
        "transcribe",
        &Transcribe {
            language: Some("en-US".to_owned()),
            transcript_names: Some(vec!["Kitchen Light".to_owned()]),
            transcript_terms: Some(vec!["thermostat".to_owned()]),
            ..Default::default()
        },
        Vec::new(),
    )
    .unwrap();
    write_event(&mut write_half, &tr).await.unwrap();
    write_event(
        &mut write_half,
        &RawEvent::from_data(
            "audio-start",
            &AudioStart {
                rate: 16_000,
                width: 2,
                channels: 1,
                timestamp: Some(0),
            },
            Vec::new(),
        )
        .unwrap(),
    )
    .await
    .unwrap();

    // Two 100ms chunks of 16 kHz mono i16 PCM = 3200 samples total.
    let chunk_pcm = vec![0u8; 3200];
    for _ in 0..2 {
        write_event(
            &mut write_half,
            &RawEvent::from_data(
                "audio-chunk",
                &AudioChunk {
                    rate: 16_000,
                    width: 2,
                    channels: 1,
                    timestamp: None,
                },
                chunk_pcm.clone(),
            )
            .unwrap(),
        )
        .await
        .unwrap();
    }
    write_event(&mut write_half, &RawEvent::empty("audio-stop"))
        .await
        .unwrap();

    let resp = read_event(&mut reader).await.unwrap().unwrap();
    assert_eq!(resp.event_type, "transcript");
    let transcript: Transcript = resp.parse_data().unwrap();
    assert_eq!(transcript.text, "samples:3200");
    assert_eq!(transcript.language.as_deref(), Some("en-US"));

    // 3. Second utterance without transcribe event, using 48 kHz stereo PCM.
    let stereo_48k = vec![0u8; 480 * 4]; // 480 frames -> 160 samples at 16 kHz mono
    write_event(
        &mut write_half,
        &RawEvent::from_data(
            "audio-chunk",
            &AudioChunk {
                rate: 48_000,
                width: 2,
                channels: 2,
                timestamp: None,
            },
            stereo_48k,
        )
        .unwrap(),
    )
    .await
    .unwrap();
    write_event(&mut write_half, &RawEvent::empty("audio-stop"))
        .await
        .unwrap();
    let resp2 = read_event(&mut reader).await.unwrap().unwrap();
    let t2: Transcript = resp2.parse_data().unwrap();
    assert_eq!(t2.text, "samples:160");
    assert_eq!(t2.language.as_deref(), Some("en"));

    {
        let reqs = recorded.lock().unwrap();
        assert_eq!(reqs.len(), 2);
        assert_eq!(
            reqs[0].0.context_phrases,
            vec!["Kitchen Light", "thermostat"]
        );
    }

    shutdown.cancel();
    task.await.unwrap();
}

#[tokio::test]
async fn streaming_flow_emits_start_chunks_stop_and_final() {
    let engine = Arc::new(MockEngine::new(true, false));
    let (addr, shutdown, task) = spawn_server(engine).await;

    let stream = TcpStream::connect(addr).await.expect("connect");
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);

    write_event(
        &mut write_half,
        &RawEvent::from_data(
            "audio-chunk",
            &AudioChunk {
                rate: 16_000,
                width: 2,
                channels: 1,
                timestamp: None,
            },
            vec![0u8; 1280], // 640 samples
        )
        .unwrap(),
    )
    .await
    .unwrap();
    write_event(&mut write_half, &RawEvent::empty("audio-stop"))
        .await
        .unwrap();

    let mut seen_types = Vec::new();
    let final_text = loop {
        let ev = read_event(&mut reader).await.unwrap().unwrap();
        seen_types.push(ev.event_type.clone());
        if ev.event_type == "transcript" {
            let t: Transcript = ev.parse_data().unwrap();
            break t.text;
        }
    };

    assert!(seen_types.contains(&"transcript-start".to_owned()));
    assert!(seen_types.contains(&"transcript-chunk".to_owned()));
    assert!(seen_types.contains(&"transcript-stop".to_owned()));
    assert_eq!(final_text, "final:640");

    shutdown.cancel();
    task.await.unwrap();
}

#[tokio::test]
async fn returns_wyoming_error_on_engine_failure() {
    let engine = Arc::new(MockEngine::new(false, true));
    let (addr, shutdown, task) = spawn_server(engine).await;

    let stream = TcpStream::connect(addr).await.expect("connect");
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);

    write_event(
        &mut write_half,
        &RawEvent::from_data(
            "audio-chunk",
            &AudioChunk {
                rate: 16_000,
                width: 2,
                channels: 1,
                timestamp: None,
            },
            vec![0u8; 640],
        )
        .unwrap(),
    )
    .await
    .unwrap();
    write_event(&mut write_half, &RawEvent::empty("audio-stop"))
        .await
        .unwrap();

    let ev = read_event(&mut reader).await.unwrap().unwrap();
    assert_eq!(ev.event_type, "error");
    assert!(
        ev.data
            .get("text")
            .and_then(|v| v.as_str())
            .is_some_and(|s| s.contains("synthetic failure"))
    );

    shutdown.cancel();
    task.await.unwrap();
}
