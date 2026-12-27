//! TinyASR inference engine with model LRU caching, `tinylid` auto-detection, and streaming support.

use std::collections::VecDeque;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use thiserror::Error;
use tokio::sync::{RwLock, mpsc};
use tracing::{debug, info, warn};

use crate::catalog::{
    SILERO_VAD_FILE, TINYLID_FILE, TINYPAR_FILE, advertised_languages_for_pack,
    all_advertised_languages, find_pack, lid_candidates, resolve_model_lang_code,
    resolve_pack_for_language,
};
use crate::config::{AppConfig, LanguageSelection, ModelSelection};
use crate::downloader::{DownloadError, ModelDownloader};
use crate::wyoming::{AsrModel, AsrProgram, Attribution, Info};

/// Maximum number of TinyASR `.tzf` model packs kept loaded in RAM simultaneously.
const MAX_CACHED_MODELS: usize = 4;

/// Errors emitted by the speech recognition engine.
#[derive(Debug, Error)]
pub enum EngineError {
    #[error("download error: {0}")]
    Download(#[from] DownloadError),
    #[error("failed to load model '{model}': {reason}")]
    ModelLoad { model: String, reason: String },
    #[error("unsupported language '{0}'")]
    UnsupportedLanguage(String),
    #[error("language '{lang}' is not supported by pinned model '{model}'")]
    LanguageNotInModel { lang: String, model: String },
    #[error("tinyasr session error: {0}")]
    Recognition(String),
    #[error("internal blocking task failed: {0}")]
    TaskJoin(String),
    #[error("engine not initialized")]
    NotInitialized,
}

/// Request metadata passed from the Wyoming server to the engine.
#[derive(Debug, Clone, Default)]
pub struct TranscribeRequest {
    pub language: Option<String>,
    pub context_phrases: Vec<String>,
}

/// Final recognition output returned by batch or streaming inference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscribeResult {
    pub text: String,
    pub language: Option<String>,
}

/// Incremental update emitted during a live streaming session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamUpdate {
    Partial(String),
    Final(TranscribeResult),
    Error(String),
}

/// Handle to an active streaming recognition session.
pub struct StreamingHandle {
    pub audio_tx: mpsc::Sender<Vec<f32>>,
    pub finish_tx: tokio::sync::oneshot::Sender<()>,
    pub updates_rx: mpsc::Receiver<StreamUpdate>,
}

/// Abstract transcription backend trait (enables deterministic mock tests).
pub trait TranscriberEngine: Send + Sync + 'static {
    /// Return Wyoming `info` metadata describing available services and languages.
    fn wyoming_info(&self) -> Info;

    /// Whether live streaming transcript chunks are enabled.
    fn supports_streaming(&self) -> bool;

    /// Transcribe a full 16 kHz mono `f32` audio buffer.
    fn transcribe_batch<'a>(
        &'a self,
        pcm_16k: Vec<f32>,
        req: TranscribeRequest,
    ) -> Pin<Box<dyn Future<Output = Result<TranscribeResult, EngineError>> + Send + 'a>>;

    /// Optionally start a live streaming session for the given request.
    /// Returns `Ok(None)` when batch fallback should be used (e.g., auto language detection).
    fn start_streaming<'a>(
        &'a self,
        req: TranscribeRequest,
    ) -> Pin<Box<dyn Future<Output = Result<Option<StreamingHandle>, EngineError>> + Send + 'a>>;
}

#[derive(Clone, Hash, PartialEq, Eq)]
enum ModelKey {
    Pack(&'static str),
    Custom(String),
}

impl ModelKey {
    fn label(&self) -> &str {
        match self {
            Self::Pack(id) => id,
            Self::Custom(spec) => spec.as_str(),
        }
    }
}

struct CachedModel {
    key: ModelKey,
    models: Arc<tinyasr::Models>,
}

struct EngineState {
    vad_path: Option<PathBuf>,
    para_path: Option<PathBuf>,
    models: VecDeque<CachedModel>,
    lid: Option<Arc<tinyasr::lid::Model>>,
    custom_langs: Vec<String>,
}

/// Production engine backed by Telegram `tinyasr` and Hugging Face model packs.
pub struct TinyAsrEngine {
    config: AppConfig,
    downloader: ModelDownloader,
    state: RwLock<EngineState>,
}

impl TinyAsrEngine {
    /// Construct a new uninitialized engine (call [`Self::preload`] before serving traffic).
    pub fn new(config: AppConfig) -> Result<Self, EngineError> {
        let downloader = ModelDownloader::new(config.models_dir.clone(), config.local_files_only)?;
        Ok(Self {
            config,
            downloader,
            state: RwLock::new(EngineState {
                vad_path: None,
                para_path: None,
                models: VecDeque::new(),
                lid: None,
                custom_langs: Vec::new(),
            }),
        })
    }

    /// Download and load Silero VAD, optional `tinypar`, and initial ASR / `tinylid` models.
    pub async fn preload(&self) -> Result<(), EngineError> {
        info!(
            tinyasr_version = tinyasr::version(),
            threads = self.config.threads,
            beam_size = self.config.beam_size,
            streaming = self.config.streaming,
            paragraph_formatting = self.config.paragraph_formatting,
            "initializing TinyASR engine"
        );

        let vad_path = self.downloader.ensure_file(SILERO_VAD_FILE).await?;
        let para_path = if self.config.paragraph_formatting {
            Some(self.downloader.ensure_file(TINYPAR_FILE).await?)
        } else {
            None
        };

        {
            let mut state = self.state.write().await;
            state.vad_path = Some(vad_path);
            state.para_path = para_path;
        }

        match &self.config.model {
            ModelSelection::Custom(spec) => {
                let loaded = self
                    .get_or_load_model(ModelKey::Custom(spec.clone()))
                    .await?;
                let langs = loaded
                    .langs()
                    .into_iter()
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                info!(model = %spec, ?langs, "preloaded custom TinyASR model");
                let mut state = self.state.write().await;
                state.custom_langs = langs;
            }
            ModelSelection::Pack(id) => {
                let loaded = self.get_or_load_model(ModelKey::Pack(id)).await?;
                info!(model = id, langs = ?loaded.langs(), "preloaded pinned TinyASR pack");
            }
            ModelSelection::Auto => match &self.config.language {
                LanguageSelection::Fixed(lang) => {
                    if let Some(pack) = resolve_pack_for_language(lang) {
                        let loaded = self.get_or_load_model(ModelKey::Pack(pack.id)).await?;
                        info!(model = pack.id, language = %lang, langs = ?loaded.langs(), "preloaded TinyASR pack");
                    } else {
                        warn!(language = %lang, "configured default language not in catalog; will wait for client requests");
                    }
                }
                LanguageSelection::Auto => {
                    self.ensure_lid().await?;
                    info!("preloaded tinylid for automatic language detection");
                }
            },
        }

        Ok(())
    }

    async fn ensure_lid(&self) -> Result<Arc<tinyasr::lid::Model>, EngineError> {
        {
            let state = self.state.read().await;
            if let Some(ref lid) = state.lid {
                return Ok(Arc::clone(lid));
            }
        }

        let vad_path = self.vad_path().await?;
        let lid_path = self.downloader.ensure_file(TINYLID_FILE).await?;
        let threads = self.config.threads;

        let lid =
            tokio::task::spawn_blocking(move || -> Result<tinyasr::lid::Model, EngineError> {
                let mut model = tinyasr::lid::Model::from_file(&lid_path).map_err(|reason| {
                    EngineError::ModelLoad {
                        model: TINYLID_FILE.to_owned(),
                        reason: reason.to_owned(),
                    }
                })?;
                let vad_bytes = std::fs::read(&vad_path).map_err(|e| EngineError::ModelLoad {
                    model: SILERO_VAD_FILE.to_owned(),
                    reason: e.to_string(),
                })?;
                model
                    .set_vad(&vad_bytes)
                    .map_err(|reason| EngineError::ModelLoad {
                        model: SILERO_VAD_FILE.to_owned(),
                        reason: reason.to_owned(),
                    })?;
                model.set_threads(threads);
                Ok(model)
            })
            .await
            .map_err(|e| EngineError::TaskJoin(e.to_string()))??;

        let arc = Arc::new(lid);
        let mut state = self.state.write().await;
        if let Some(ref existing) = state.lid {
            return Ok(Arc::clone(existing));
        }
        state.lid = Some(Arc::clone(&arc));
        Ok(arc)
    }

    async fn vad_path(&self) -> Result<PathBuf, EngineError> {
        let state = self.state.read().await;
        state.vad_path.clone().ok_or(EngineError::NotInitialized)
    }

    async fn para_path(&self) -> Option<PathBuf> {
        let state = self.state.read().await;
        state.para_path.clone()
    }

    async fn get_or_load_model(&self, key: ModelKey) -> Result<Arc<tinyasr::Models>, EngineError> {
        {
            let mut state = self.state.write().await;
            if let Some(pos) = state.models.iter().position(|c| c.key == key) {
                let entry = state.models.remove(pos).expect("index valid");
                let arc = Arc::clone(&entry.models);
                state.models.push_back(entry);
                return Ok(arc);
            }
        }

        let vad_path = self.vad_path().await?;
        let para_path = self.para_path().await;
        let asr_path = match &key {
            ModelKey::Pack(id) => {
                let pack = find_pack(id).ok_or_else(|| EngineError::ModelLoad {
                    model: (*id).to_owned(),
                    reason: "unknown pack id".to_owned(),
                })?;
                self.downloader.ensure_file(&pack.filename()).await?
            }
            ModelKey::Custom(spec) => self.downloader.resolve_custom_model(spec).await?,
        };

        let threads = self.config.threads;
        let label = key.label().to_owned();
        let loaded =
            tokio::task::spawn_blocking(move || -> Result<tinyasr::Models, EngineError> {
                let mut models =
                    tinyasr::Models::load_file(&asr_path, &vad_path).map_err(|reason| {
                        EngineError::ModelLoad {
                            model: label.clone(),
                            reason: reason.to_owned(),
                        }
                    })?;
                if let Some(ref para) = para_path {
                    models
                        .set_para_file(Some(para))
                        .map_err(|reason| EngineError::ModelLoad {
                            model: TINYPAR_FILE.to_owned(),
                            reason: reason.to_owned(),
                        })?;
                }
                models.set_threads(threads);
                Ok(models)
            })
            .await
            .map_err(|e| EngineError::TaskJoin(e.to_string()))??;

        let arc = Arc::new(loaded);
        let mut state = self.state.write().await;
        if let Some(pos) = state.models.iter().position(|c| c.key == key) {
            let entry = state.models.remove(pos).expect("index valid");
            let existing = Arc::clone(&entry.models);
            state.models.push_back(entry);
            return Ok(existing);
        }
        while state.models.len() >= MAX_CACHED_MODELS {
            if let Some(evicted) = state.models.pop_front() {
                info!(
                    model = evicted.key.label(),
                    "evicting least-recently-used TinyASR model from RAM"
                );
            }
        }
        state.models.push_back(CachedModel {
            key,
            models: Arc::clone(&arc),
        });
        Ok(arc)
    }

    fn effective_language_request(&self, req_lang: Option<&str>) -> Option<String> {
        if let Some(raw) = req_lang.map(str::trim).filter(|s| !s.is_empty()) {
            if raw.eq_ignore_ascii_case("auto") {
                return None;
            }
            return Some(raw.to_owned());
        }
        match &self.config.language {
            LanguageSelection::Fixed(lang) => Some(lang.clone()),
            LanguageSelection::Auto => None,
        }
    }

    fn merged_context_phrases(&self, req_phrases: &[String]) -> Vec<String> {
        let mut merged = Vec::with_capacity(self.config.context_phrases.len() + req_phrases.len());
        for p in self.config.context_phrases.iter().chain(req_phrases.iter()) {
            let trimmed = p.trim();
            if !trimmed.is_empty() && !merged.iter().any(|existing: &String| existing == trimmed) {
                merged.push(trimmed.to_owned());
            }
        }
        merged
    }

    async fn resolve_model_and_lang(
        &self,
        lang_hint: &str,
    ) -> Result<(Arc<tinyasr::Models>, String), EngineError> {
        let key = match &self.config.model {
            ModelSelection::Custom(spec) => ModelKey::Custom(spec.clone()),
            ModelSelection::Pack(id) => ModelKey::Pack(id),
            ModelSelection::Auto => {
                let pack = resolve_pack_for_language(lang_hint)
                    .ok_or_else(|| EngineError::UnsupportedLanguage(lang_hint.to_owned()))?;
                ModelKey::Pack(pack.id)
            }
        };

        let models = self.get_or_load_model(key.clone()).await?;
        let resolved = {
            let model_langs = models.langs();
            resolve_model_lang_code(lang_hint, &model_langs)
                .ok_or_else(|| EngineError::LanguageNotInModel {
                    lang: lang_hint.to_owned(),
                    model: key.label().to_owned(),
                })?
                .to_owned()
        };
        Ok((models, resolved))
    }

    async fn detect_language_auto(
        &self,
        pcm_16k: &[f32],
    ) -> Result<Option<(String, f32)>, EngineError> {
        let lid = self.ensure_lid().await?;
        let candidates: Vec<String> = match &self.config.model {
            ModelSelection::Custom(_) => {
                let state = self.state.read().await;
                state.custom_langs.clone()
            }
            ModelSelection::Pack(id) => find_pack(id)
                .map(|p| p.langs.iter().map(|s| (*s).to_owned()).collect())
                .unwrap_or_default(),
            ModelSelection::Auto => lid_candidates().into_iter().map(str::to_owned).collect(),
        };

        let audio = pcm_16k.to_vec();
        let detected = tokio::task::spawn_blocking(move || {
            let refs: Vec<&str> = candidates.iter().map(String::as_str).collect();
            lid.detect(&audio, &refs)
        })
        .await
        .map_err(|e| EngineError::TaskJoin(e.to_string()))?;

        Ok(detected)
    }

    fn build_model_info(&self) -> AsrModel {
        let (name, description, languages) = match &self.config.model {
            ModelSelection::Pack(id) => {
                if let Some(pack) = find_pack(id) {
                    (
                        pack.id.to_owned(),
                        Some(format!("TinyASR INT4 pack ({})", pack.description)),
                        advertised_languages_for_pack(pack),
                    )
                } else {
                    (
                        (*id).to_owned(),
                        Some("TinyASR INT4 pack".to_owned()),
                        Vec::new(),
                    )
                }
            }
            ModelSelection::Custom(spec) => {
                let langs = self
                    .state
                    .try_read()
                    .map(|s| s.custom_langs.clone())
                    .unwrap_or_default();
                (
                    "custom".to_owned(),
                    Some(format!("Custom TinyASR model ({spec})")),
                    langs,
                )
            }
            ModelSelection::Auto => (
                "auto".to_owned(),
                Some("TinyASR INT4 multilingual models (auto-downloaded on demand)".to_owned()),
                all_advertised_languages(),
            ),
        };

        AsrModel {
            name,
            attribution: Attribution {
                name: "TelegramMessenger / dkaraush".to_owned(),
                url: "https://huggingface.co/TelegramMessenger/TinyASR".to_owned(),
            },
            installed: true,
            description,
            version: Some(tinyasr::version().to_string()),
            languages,
        }
    }
}

impl TranscriberEngine for TinyAsrEngine {
    fn wyoming_info(&self) -> Info {
        Info {
            asr: vec![AsrProgram {
                name: "tinyasr".to_owned(),
                attribution: Attribution {
                    name: "Telegram TinyASR".to_owned(),
                    url: "https://github.com/dkaraush/tinyasr".to_owned(),
                },
                installed: true,
                description: Some(
                    "Lightweight offline multilingual speech-to-text (INT4 Zipformer/Zapformer)"
                        .to_owned(),
                ),
                version: Some(env!("CARGO_PKG_VERSION").to_owned()),
                models: vec![self.build_model_info()],
                supports_transcript_streaming: self.config.streaming,
                requires_external_vad: true,
                prefers_auto_gain_enabled: true,
                prefers_noise_reduction_enabled: true,
            }],
            ..Info::default()
        }
    }

    fn supports_streaming(&self) -> bool {
        self.config.streaming
    }

    fn transcribe_batch<'a>(
        &'a self,
        pcm_16k: Vec<f32>,
        req: TranscribeRequest,
    ) -> Pin<Box<dyn Future<Output = Result<TranscribeResult, EngineError>> + Send + 'a>> {
        Box::pin(async move {
            if pcm_16k.is_empty() {
                return Ok(TranscribeResult {
                    text: String::new(),
                    language: self.effective_language_request(req.language.as_deref()),
                });
            }

            let target_lang = match self.effective_language_request(req.language.as_deref()) {
                Some(lang) => lang,
                None => match self.detect_language_auto(&pcm_16k).await? {
                    Some((lang, prob)) => {
                        debug!(language = %lang, prob = format_args!("{prob:.3}"), "tinylid detected spoken language");
                        lang
                    }
                    None => {
                        debug!("tinylid found no speech in audio");
                        return Ok(TranscribeResult {
                            text: String::new(),
                            language: None,
                        });
                    }
                },
            };

            let (models, model_lang) = self.resolve_model_and_lang(&target_lang).await?;
            let beam = self.config.beam_size;
            let phrases = self.merged_context_phrases(&req.context_phrases);

            let text = tokio::task::spawn_blocking(move || -> Result<String, EngineError> {
                let mut tx = tinyasr::Transcription::new(&models, &model_lang, beam)
                    .map_err(EngineError::Recognition)?;
                if !phrases.is_empty() {
                    let refs: Vec<&str> = phrases.iter().map(String::as_str).collect();
                    tx.set_context_phrases(&refs, tinyasr::DEFAULT_CONTEXT_SCORE);
                }
                tx.push(&pcm_16k);
                tx.finish();

                let mut all_words = Vec::new();
                for piece in tx {
                    all_words.extend(piece);
                }
                Ok(format_words(&all_words))
            })
            .await
            .map_err(|e| EngineError::TaskJoin(e.to_string()))??;

            Ok(TranscribeResult {
                text,
                language: Some(target_lang),
            })
        })
    }

    fn start_streaming<'a>(
        &'a self,
        req: TranscribeRequest,
    ) -> Pin<Box<dyn Future<Output = Result<Option<StreamingHandle>, EngineError>> + Send + 'a>>
    {
        Box::pin(async move {
            if !self.config.streaming {
                return Ok(None);
            }
            // Auto language detection needs speech samples first; fall back to batch mode.
            let Some(target_lang) = self.effective_language_request(req.language.as_deref()) else {
                return Ok(None);
            };

            let (models, model_lang) = self.resolve_model_and_lang(&target_lang).await?;
            let beam = self.config.beam_size;
            let phrases = self.merged_context_phrases(&req.context_phrases);

            let (audio_tx, mut audio_rx) = mpsc::channel::<Vec<f32>>(64);
            let (finish_tx, mut finish_rx) = tokio::sync::oneshot::channel::<()>();
            let (updates_tx, updates_rx) = mpsc::channel::<StreamUpdate>(64);

            tokio::task::spawn_blocking(move || {
                let opts = tinyasr::Options {
                    beam,
                    ..Default::default()
                };
                let mut session = match tinyasr::Session::new(&models, &model_lang, opts) {
                    Ok(s) => s,
                    Err(err) => {
                        let _ = updates_tx.blocking_send(StreamUpdate::Error(err));
                        return;
                    }
                };
                if !phrases.is_empty() {
                    let refs: Vec<&str> = phrases.iter().map(String::as_str).collect();
                    session.set_context_phrases(&refs, tinyasr::DEFAULT_CONTEXT_SCORE);
                }

                let mut committed: Vec<tinyasr::Word> = Vec::new();
                let mut last_emitted = String::new();

                let mut handle_events = |events: Vec<tinyasr::Event>| {
                    let mut open_words: Vec<tinyasr::Word> = Vec::new();
                    let mut tail_words: Vec<tinyasr::Word> = Vec::new();
                    let mut changed = false;
                    for ev in events {
                        match ev {
                            tinyasr::Event::Commit(words) => {
                                committed.extend(words);
                                changed = true;
                            }
                            tinyasr::Event::Replace(words) => {
                                committed = words;
                                changed = true;
                            }
                            tinyasr::Event::Partial { open, tail } => {
                                open_words = open;
                                tail_words = tail;
                                changed = true;
                            }
                            tinyasr::Event::Eou { .. } => {}
                        }
                    }
                    if changed {
                        let mut combined = committed.clone();
                        combined.extend(open_words);
                        combined.extend(tail_words);
                        let text = format_words(&combined);
                        if text != last_emitted {
                            last_emitted = text.clone();
                            let _ = updates_tx.blocking_send(StreamUpdate::Partial(text));
                        }
                    }
                };

                loop {
                    // Prefer draining queued audio chunks before finishing.
                    match audio_rx.try_recv() {
                        Ok(chunk) => {
                            if !chunk.is_empty() {
                                let events = session.push(&chunk);
                                handle_events(events);
                            }
                            continue;
                        }
                        Err(mpsc::error::TryRecvError::Disconnected) => break,
                        Err(mpsc::error::TryRecvError::Empty) => {}
                    }

                    if finish_rx.try_recv().is_ok() {
                        while let Ok(chunk) = audio_rx.try_recv() {
                            if !chunk.is_empty() {
                                let events = session.push(&chunk);
                                handle_events(events);
                            }
                        }
                        break;
                    }

                    match audio_rx.blocking_recv() {
                        Some(chunk) => {
                            if !chunk.is_empty() {
                                let events = session.push(&chunk);
                                handle_events(events);
                            }
                        }
                        None => break,
                    }
                }

                let final_events = session.finish();
                handle_events(final_events);
                let final_text = format_words(&committed);
                let _ = updates_tx.blocking_send(StreamUpdate::Final(TranscribeResult {
                    text: final_text,
                    language: Some(target_lang),
                }));
            });

            Ok(Some(StreamingHandle {
                audio_tx,
                finish_tx,
                updates_rx,
            }))
        })
    }
}

/// Join recognized TinyASR words into a readable transcript string, respecting `word.join`
/// (e.g. Chinese characters / Khmer syllables) and paragraph breaks.
#[must_use]
pub fn format_words(words: &[tinyasr::Word]) -> String {
    let mut out = String::new();
    for word in words {
        if word.text.is_empty() {
            continue;
        }
        let starts_newline = word.text.starts_with('\n');
        let ends_newline = out.ends_with('\n');
        if !out.is_empty() && !word.join && !starts_newline && !ends_newline {
            out.push(' ');
        }
        out.push_str(&word.text);
    }
    out.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(text: &str, join: bool) -> tinyasr::Word {
        tinyasr::Word {
            text: text.to_owned(),
            start: 0.0,
            end: 0.1,
            join,
        }
    }

    #[test]
    fn formats_latin_cjk_and_paragraph_breaks() {
        let latin = [
            w("Turn", false),
            w("on", false),
            w("the", false),
            w("lights.", false),
        ];
        assert_eq!(format_words(&latin), "Turn on the lights.");

        let cjk = [
            w("你", false),
            w("好", true),
            w("世", true),
            w("界。", true),
        ];
        assert_eq!(format_words(&cjk), "你好世界。");

        let paras = [w("First.", false), w("\n\nSecond.", false)];
        assert_eq!(format_words(&paras), "First.\n\nSecond.");

        let empty: [tinyasr::Word; 0] = [];
        assert_eq!(format_words(&empty), "");
    }

    #[test]
    fn catalog_helper_matches_expected_base_languages() {
        let candidates = crate::catalog::lid_candidates();
        assert!(candidates.contains(&"en"));
        assert!(candidates.contains(&"de"));
        assert!(candidates.contains(&"zh"));
    }
}
