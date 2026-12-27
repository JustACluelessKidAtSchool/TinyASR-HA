//! CLI flags, Home Assistant `/data/options.json` loading, and validated runtime configuration.

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};

use clap::Parser;
use serde::Deserialize;
use thiserror::Error;

/// Default Wyoming TCP listen URI.
pub const DEFAULT_URI: &str = "tcp://0.0.0.0:10300";
/// Minimum allowed decoding beam width.
pub const MIN_BEAM_SIZE: usize = 1;
/// Maximum allowed decoding beam width.
pub const MAX_BEAM_SIZE: usize = 8;
/// Maximum configurable worker thread count.
pub const MAX_THREADS: usize = 16;

/// Errors produced when parsing CLI flags or Home Assistant options.
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to read options file {path}: {source}")]
    ReadOptions {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse options file {path}: {source}")]
    ParseOptions {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("invalid listen URI '{uri}': {reason}")]
    InvalidUri { uri: String, reason: String },
    #[error("custom model path must be set when model is set to 'custom'")]
    MissingCustomModel,
    #[error("unknown model pack '{0}'")]
    UnknownModelPack(String),
}

/// Command-line arguments for `tinyasr-wyoming`.
#[derive(Debug, Parser)]
#[command(
    name = "tinyasr-wyoming",
    version,
    about = "Wyoming Protocol STT server powered by Telegram TinyASR"
)]
pub struct CliArgs {
    /// Listen URI (tcp://host:port).
    #[arg(long, env = "TINYASR_URI", default_value = DEFAULT_URI)]
    pub uri: String,

    /// Optional path to Home Assistant app options JSON (/data/options.json).
    #[arg(long, env = "TINYASR_OPTIONS_FILE")]
    pub options_file: Option<PathBuf>,

    /// Persistent data directory (models are stored under <data-dir>/models).
    #[arg(long, env = "TINYASR_DATA_DIR", default_value = "/data")]
    pub data_dir: PathBuf,

    /// App configuration directory (custom models may live under <config-dir>/models).
    #[arg(long, env = "TINYASR_CONFIG_DIR", default_value = "/config")]
    pub config_dir: PathBuf,

    /// Run a Wyoming describe healthcheck against --uri and exit.
    #[arg(long)]
    pub healthcheck: bool,

    /// Override model pack (auto, pack id, or custom).
    #[arg(long, env = "TINYASR_MODEL")]
    pub model: Option<String>,

    /// Override custom model path or URL.
    #[arg(long, env = "TINYASR_CUSTOM_MODEL")]
    pub custom_model: Option<String>,

    /// Override default language (BCP-47 / ISO code, or auto).
    #[arg(long, env = "TINYASR_LANGUAGE")]
    pub language: Option<String>,

    /// Override full-context decoding beam size (1..=8).
    #[arg(long, env = "TINYASR_BEAM_SIZE")]
    pub beam_size: Option<usize>,

    /// Override inference worker threads (0 = auto).
    #[arg(long, env = "TINYASR_THREADS")]
    pub threads: Option<usize>,

    /// Enable Wyoming transcript streaming events.
    #[arg(long, env = "TINYASR_STREAMING")]
    pub streaming: Option<bool>,

    /// Enable optional tinypar paragraph formatting model.
    #[arg(long, env = "TINYASR_PARAGRAPH_FORMATTING")]
    pub paragraph_formatting: Option<bool>,

    /// Comma-separated hotwords/phrases for context biasing.
    #[arg(long, env = "TINYASR_CONTEXT_PHRASES")]
    pub context_phrases: Option<String>,

    /// Disable Hugging Face downloads and use only local/cached models.
    #[arg(long, env = "TINYASR_LOCAL_FILES_ONLY")]
    pub local_files_only: Option<bool>,

    /// Enable mDNS/Zeroconf advertisement for _wyoming._tcp.local.
    #[arg(long, env = "TINYASR_ZEROCONF")]
    pub zeroconf: Option<bool>,

    /// Enable verbose DEBUG logging.
    #[arg(long, env = "TINYASR_DEBUG")]
    pub debug: bool,
}

/// Raw JSON schema written by Home Assistant Supervisor to `/data/options.json`.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct HaOptions {
    pub model: String,
    pub custom_model: Option<String>,
    pub language: String,
    pub beam_size: usize,
    pub threads: usize,
    pub streaming: bool,
    pub paragraph_formatting: bool,
    pub context_phrases: Option<String>,
    pub local_files_only: bool,
    pub zeroconf: bool,
    pub debug_logging: bool,
}

impl Default for HaOptions {
    fn default() -> Self {
        Self {
            model: "auto".to_owned(),
            custom_model: None,
            language: "en".to_owned(),
            beam_size: tinyasr::DEFAULT_BEAM,
            threads: 0,
            streaming: false,
            paragraph_formatting: false,
            context_phrases: None,
            local_files_only: false,
            zeroconf: true,
            debug_logging: false,
        }
    }
}

/// Which model pack strategy to use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelSelection {
    /// Choose the pack automatically from the requested or detected language.
    Auto,
    /// Pin a specific named pack from the TinyASR Hugging Face catalog.
    Pack(&'static str),
    /// Load a custom model from a local path or HTTP(S) URL.
    Custom(String),
}

/// Default language policy when a client does not override language per request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LanguageSelection {
    /// Run `tinylid` spoken language detection on incoming speech.
    Auto,
    /// Use a specific requested language tag (normalized lazily for each model).
    Fixed(String),
}

/// Validated runtime configuration derived from CLI flags and `options.json`.
#[derive(Debug, Clone)]
pub struct AppConfig {
    pub listen_addr: SocketAddr,
    pub model: ModelSelection,
    pub language: LanguageSelection,
    pub beam_size: usize,
    pub threads: usize,
    pub streaming: bool,
    pub paragraph_formatting: bool,
    pub context_phrases: Vec<String>,
    pub local_files_only: bool,
    pub zeroconf: bool,
    pub debug_logging: bool,
    pub models_dir: PathBuf,
    pub config_dir: PathBuf,
}

impl AppConfig {
    /// Load configuration from CLI arguments and an optional Home Assistant options file.
    pub fn from_cli(args: &CliArgs) -> Result<Self, ConfigError> {
        let mut opts = if let Some(path) = &args.options_file {
            load_ha_options(path)?
        } else {
            HaOptions::default()
        };

        if let Some(m) = &args.model {
            opts.model = m.clone();
        }
        if let Some(cm) = &args.custom_model {
            opts.custom_model = Some(cm.clone());
        }
        if let Some(l) = &args.language {
            opts.language = l.clone();
        }
        if let Some(b) = args.beam_size {
            opts.beam_size = b;
        }
        if let Some(t) = args.threads {
            opts.threads = t;
        }
        if let Some(s) = args.streaming {
            opts.streaming = s;
        }
        if let Some(p) = args.paragraph_formatting {
            opts.paragraph_formatting = p;
        }
        if let Some(cp) = &args.context_phrases {
            opts.context_phrases = Some(cp.clone());
        }
        if let Some(local) = args.local_files_only {
            opts.local_files_only = local;
        }
        if let Some(zc) = args.zeroconf {
            opts.zeroconf = zc;
        }
        if args.debug {
            opts.debug_logging = true;
        }

        let listen_addr = parse_tcp_uri(&args.uri)?;
        let model = parse_model_selection(&opts.model, opts.custom_model.as_deref())?;
        let language = parse_language_selection(&opts.language);
        let beam_size = opts.beam_size.clamp(MIN_BEAM_SIZE, MAX_BEAM_SIZE);
        let threads = resolve_threads(opts.threads);
        let context_phrases = parse_context_phrases(opts.context_phrases.as_deref());

        Ok(Self {
            listen_addr,
            model,
            language,
            beam_size,
            threads,
            streaming: opts.streaming,
            paragraph_formatting: opts.paragraph_formatting,
            context_phrases,
            local_files_only: opts.local_files_only,
            zeroconf: opts.zeroconf,
            debug_logging: opts.debug_logging,
            models_dir: args.data_dir.join("models"),
            config_dir: args.config_dir.clone(),
        })
    }
}

/// Read `options.json` if it exists; fall back to defaults when missing.
pub fn load_ha_options(path: &Path) -> Result<HaOptions, ConfigError> {
    if !path.exists() {
        return Ok(HaOptions::default());
    }
    let content = std::fs::read_to_string(path).map_err(|source| ConfigError::ReadOptions {
        path: path.to_path_buf(),
        source,
    })?;
    serde_json::from_str(&content).map_err(|source| ConfigError::ParseOptions {
        path: path.to_path_buf(),
        source,
    })
}

/// Parse a `tcp://host:port` URI into a [`SocketAddr`].
pub fn parse_tcp_uri(uri: &str) -> Result<SocketAddr, ConfigError> {
    let stripped = uri
        .strip_prefix("tcp://")
        .ok_or_else(|| ConfigError::InvalidUri {
            uri: uri.to_owned(),
            reason: "URI must start with tcp://".to_owned(),
        })?;
    stripped
        .parse::<SocketAddr>()
        .map_err(|err| ConfigError::InvalidUri {
            uri: uri.to_owned(),
            reason: err.to_string(),
        })
}

/// Convert a bind address (such as `0.0.0.0:10300`) into a loopback healthcheck target.
#[must_use]
pub fn healthcheck_addr(addr: SocketAddr) -> SocketAddr {
    let ip = match addr.ip() {
        IpAddr::V4(v4) if v4.is_unspecified() => IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        IpAddr::V6(v6) if v6.is_unspecified() => IpAddr::V6(std::net::Ipv6Addr::LOCALHOST),
        other => other,
    };
    SocketAddr::new(ip, addr.port())
}

fn parse_model_selection(
    model: &str,
    custom_model: Option<&str>,
) -> Result<ModelSelection, ConfigError> {
    let trimmed = model.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
        return Ok(ModelSelection::Auto);
    }
    if trimmed.eq_ignore_ascii_case("custom") {
        let spec = custom_model
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or(ConfigError::MissingCustomModel)?;
        return Ok(ModelSelection::Custom(spec.to_owned()));
    }
    let pack = crate::catalog::find_pack(trimmed)
        .ok_or_else(|| ConfigError::UnknownModelPack(trimmed.to_owned()))?;
    Ok(ModelSelection::Pack(pack.id))
}

fn parse_language_selection(lang: &str) -> LanguageSelection {
    let trimmed = lang.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
        LanguageSelection::Auto
    } else {
        LanguageSelection::Fixed(trimmed.to_owned())
    }
}

fn parse_context_phrases(raw: Option<&str>) -> Vec<String> {
    let Some(raw) = raw else {
        return Vec::new();
    };
    raw.split([',', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn resolve_threads(requested: usize) -> usize {
    if requested > 0 {
        return requested.min(MAX_THREADS);
    }
    let detected = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1);
    if cfg!(any(target_arch = "aarch64", target_arch = "arm")) {
        detected.clamp(1, 4)
    } else {
        detected.clamp(1, MAX_THREADS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tcp_uri_and_healthcheck_loopback() {
        let addr = parse_tcp_uri("tcp://0.0.0.0:10300").expect("valid uri");
        assert_eq!(addr.port(), 10300);
        assert_eq!(healthcheck_addr(addr).to_string(), "127.0.0.1:10300");

        let v6 = parse_tcp_uri("tcp://[::]:10301").expect("valid v6 uri");
        assert_eq!(healthcheck_addr(v6).to_string(), "[::1]:10301");

        assert!(parse_tcp_uri("unix:///tmp/test.sock").is_err());
    }

    #[test]
    fn parses_ha_options_with_defaults_and_clamps() {
        let json = r#"{
            "model": "en-ru-uk",
            "language": "en",
            "beam_size": 99,
            "context_phrases": "Living room, Kitchen Light\n Thermostat "
        }"#;
        let opts: HaOptions = serde_json::from_str(json).expect("valid json");
        assert_eq!(opts.model, "en-ru-uk");
        assert_eq!(opts.beam_size, 99);
        assert!(opts.zeroconf);
        assert!(!opts.streaming);
        assert!(!opts.local_files_only);

        let phrases = parse_context_phrases(opts.context_phrases.as_deref());
        assert_eq!(phrases, vec!["Living room", "Kitchen Light", "Thermostat"]);
        assert_eq!(opts.beam_size.clamp(MIN_BEAM_SIZE, MAX_BEAM_SIZE), 8);
    }

    #[test]
    fn validates_model_selection() {
        assert_eq!(
            parse_model_selection("auto", None).expect("auto"),
            ModelSelection::Auto
        );
        assert_eq!(
            parse_model_selection("en-ru-uk", None).expect("pack"),
            ModelSelection::Pack("en-ru-uk")
        );
        assert!(parse_model_selection("custom", None).is_err());
        assert!(parse_model_selection("custom", Some("  ")).is_err());
        assert_eq!(
            parse_model_selection("custom", Some("/config/models/foo.tzf")).expect("custom"),
            ModelSelection::Custom("/config/models/foo.tzf".to_owned())
        );
        assert!(parse_model_selection("does-not-exist", None).is_err());
    }

    #[test]
    fn cli_loads_missing_options_file_as_defaults() {
        let args = CliArgs::parse_from([
            "tinyasr-wyoming",
            "--options-file",
            "/tmp/definitely-missing-tinyasr-options.json",
            "--beam-size",
            "0",
        ]);
        let cfg = AppConfig::from_cli(&args).expect("config should load");
        assert_eq!(cfg.beam_size, 1);
        assert_eq!(cfg.model, ModelSelection::Auto);
        assert_eq!(cfg.language, LanguageSelection::Fixed("en".to_owned()));
        assert!(cfg.threads >= 1);
    }
}
