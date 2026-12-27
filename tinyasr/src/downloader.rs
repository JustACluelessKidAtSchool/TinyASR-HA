//! Model downloading, gzip decompression, caching, and custom model resolution.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use flate2::read::GzDecoder;
use futures_util::StreamExt;
use thiserror::Error;
use tokio::sync::Mutex;
use tracing::{debug, info};

use crate::catalog::HF_MODELS_BASE_URL;

const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Errors emitted while fetching or decompressing model files.
#[derive(Debug, Error)]
pub enum DownloadError {
    #[error("local_files_only is enabled and model file is missing: {path}")]
    OfflineMissing { path: PathBuf },
    #[error("custom local model not found: {path}")]
    CustomNotFound { path: PathBuf },
    #[error("http client initialization failed: {0}")]
    ClientInit(reqwest::Error),
    #[error("http request failed for {url}: {source}")]
    Http {
        url: String,
        #[source]
        source: reqwest::Error,
    },
    #[error("server returned status {status} for {url}")]
    Status { url: String, status: u16 },
    #[error("i/o error on {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// Thread-safe model cache and downloader with per-file request coalescing.
pub struct ModelDownloader {
    client: reqwest::Client,
    models_dir: PathBuf,
    base_url: String,
    local_files_only: bool,
    locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

impl ModelDownloader {
    /// Create a downloader using the official Hugging Face `TelegramMessenger/TinyASR` base URL.
    pub fn new(models_dir: PathBuf, local_files_only: bool) -> Result<Self, DownloadError> {
        Self::with_base_url(models_dir, HF_MODELS_BASE_URL.to_owned(), local_files_only)
    }

    /// Create a downloader pointing at a custom base URL (useful for mirrors or tests).
    pub fn with_base_url(
        models_dir: PathBuf,
        base_url: String,
        local_files_only: bool,
    ) -> Result<Self, DownloadError> {
        let client = reqwest::Client::builder()
            .user_agent(concat!("tinyasr-wyoming/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(300))
            .build()
            .map_err(DownloadError::ClientInit)?;
        Ok(Self {
            client,
            models_dir,
            base_url: if base_url.ends_with('/') {
                base_url
            } else {
                format!("{base_url}/")
            },
            local_files_only,
            locks: Mutex::new(HashMap::new()),
        })
    }

    /// Ensure an uncompressed model file exists in `models_dir`, downloading `<filename>.gz` if needed.
    pub async fn ensure_file(&self, filename: &str) -> Result<PathBuf, DownloadError> {
        let dest = self.models_dir.join(filename);
        let file_lock = self.file_lock(filename).await;
        let _guard = file_lock.lock().await;

        if file_exists_non_empty(&dest) {
            debug!(path = %dest.display(), "model file already cached");
            return Ok(dest);
        }
        if self.local_files_only {
            return Err(DownloadError::OfflineMissing { path: dest });
        }

        tokio::fs::create_dir_all(&self.models_dir)
            .await
            .map_err(|source| DownloadError::Io {
                path: self.models_dir.clone(),
                source,
            })?;

        let gz_url = format!("{}{}.gz", self.base_url, filename);
        let plain_url = format!("{}{}", self.base_url, filename);

        info!(file = filename, url = %gz_url, "downloading TinyASR model asset");
        match self.download_and_unpack(&gz_url, &dest).await {
            Ok(()) => {
                info!(file = filename, path = %dest.display(), "model asset ready");
                Ok(dest)
            }
            Err(DownloadError::Status { status: 404, .. }) => {
                debug!(file = filename, url = %plain_url, "gzip asset not found, trying uncompressed URL");
                self.download_and_unpack(&plain_url, &dest).await?;
                info!(file = filename, path = %dest.display(), "model asset ready");
                Ok(dest)
            }
            Err(err) => Err(err),
        }
    }

    /// Resolve a custom model specification (local `.tzf`/`.tzf.gz` path or `http(s)://` URL).
    pub async fn resolve_custom_model(&self, spec: &str) -> Result<PathBuf, DownloadError> {
        let trimmed = spec.trim();
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            let cache_name = custom_cache_filename(trimmed);
            let dest = self.models_dir.join(&cache_name);
            let lock = self.file_lock(&cache_name).await;
            let _guard = lock.lock().await;

            if file_exists_non_empty(&dest) {
                return Ok(dest);
            }
            if self.local_files_only {
                return Err(DownloadError::OfflineMissing { path: dest });
            }
            tokio::fs::create_dir_all(&self.models_dir)
                .await
                .map_err(|source| DownloadError::Io {
                    path: self.models_dir.clone(),
                    source,
                })?;
            info!(url = trimmed, dest = %dest.display(), "downloading custom TinyASR model");
            self.download_and_unpack(trimmed, &dest).await?;
            return Ok(dest);
        }

        let local_path = PathBuf::from(trimmed);
        if !local_path.exists() {
            return Err(DownloadError::CustomNotFound { path: local_path });
        }
        if is_gzip_file(&local_path)? {
            let stem = local_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("custom.tzf.gz");
            let unpacked_name = stem.strip_suffix(".gz").unwrap_or("custom.tzf");
            let dest = self.models_dir.join(format!("custom-{unpacked_name}"));
            let lock = self.file_lock(&format!("custom-{unpacked_name}")).await;
            let _guard = lock.lock().await;

            if !is_cache_fresh(&local_path, &dest) {
                tokio::fs::create_dir_all(&self.models_dir)
                    .await
                    .map_err(|source| DownloadError::Io {
                        path: self.models_dir.clone(),
                        source,
                    })?;
                let src = local_path.clone();
                let dst = dest.clone();
                tokio::task::spawn_blocking(move || unpack_file_atomically(&src, &dst))
                    .await
                    .map_err(|e| DownloadError::Io {
                        path: dest.clone(),
                        source: std::io::Error::other(e.to_string()),
                    })??;
            }
            Ok(dest)
        } else {
            Ok(local_path)
        }
    }

    async fn file_lock(&self, key: &str) -> Arc<Mutex<()>> {
        let mut locks = self.locks.lock().await;
        Arc::clone(
            locks
                .entry(key.to_owned())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
    }

    async fn download_and_unpack(&self, url: &str, dest: &Path) -> Result<(), DownloadError> {
        let response = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|source| DownloadError::Http {
                url: url.to_owned(),
                source,
            })?;

        let status = response.status();
        if !status.is_success() {
            return Err(DownloadError::Status {
                url: url.to_owned(),
                status: status.as_u16(),
            });
        }

        let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let raw_tmp = dest.with_extension(format!("download.{seq}.tmp"));
        let mut raw_file =
            tokio::fs::File::create(&raw_tmp)
                .await
                .map_err(|source| DownloadError::Io {
                    path: raw_tmp.clone(),
                    source,
                })?;

        let mut stream = response.bytes_stream();
        while let Some(chunk_res) = stream.next().await {
            let chunk = match chunk_res {
                Ok(c) => c,
                Err(source) => {
                    let _ = tokio::fs::remove_file(&raw_tmp).await;
                    return Err(DownloadError::Http {
                        url: url.to_owned(),
                        source,
                    });
                }
            };
            if let Err(source) = tokio::io::AsyncWriteExt::write_all(&mut raw_file, &chunk).await {
                let _ = tokio::fs::remove_file(&raw_tmp).await;
                return Err(DownloadError::Io {
                    path: raw_tmp.clone(),
                    source,
                });
            }
        }
        if let Err(source) = tokio::io::AsyncWriteExt::flush(&mut raw_file).await {
            let _ = tokio::fs::remove_file(&raw_tmp).await;
            return Err(DownloadError::Io {
                path: raw_tmp,
                source,
            });
        }
        drop(raw_file);

        let dest_owned = dest.to_path_buf();
        let raw_owned = raw_tmp.clone();
        let unpack_res =
            tokio::task::spawn_blocking(move || unpack_file_atomically(&raw_owned, &dest_owned))
                .await
                .map_err(|e| DownloadError::Io {
                    path: dest.to_path_buf(),
                    source: std::io::Error::other(e.to_string()),
                })?;

        let _ = tokio::fs::remove_file(&raw_tmp).await;
        unpack_res
    }
}

fn file_exists_non_empty(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0)
}

fn is_cache_fresh(src: &Path, dst: &Path) -> bool {
    let (Ok(sm), Ok(dm)) = (std::fs::metadata(src), std::fs::metadata(dst)) else {
        return false;
    };
    if dm.len() == 0 {
        return false;
    }
    match (sm.modified(), dm.modified()) {
        (Ok(st), Ok(dt)) => dt >= st,
        _ => true,
    }
}

fn is_gzip_file(path: &Path) -> Result<bool, DownloadError> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|source| DownloadError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut magic = [0u8; 2];
    let n = file.read(&mut magic).map_err(|source| DownloadError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(n == 2 && magic == GZIP_MAGIC)
}

/// Decompress `src` if gzip-encoded (or copy raw bytes otherwise) atomically into `dest`.
pub fn unpack_file_atomically(src: &Path, dest: &Path) -> Result<(), DownloadError> {
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let out_tmp = dest.with_extension(format!("unpack.{seq}.tmp"));
    let is_gz = is_gzip_file(src)?;

    let write_res = (|| -> Result<(), std::io::Error> {
        let input = std::fs::File::open(src)?;
        let mut out = std::fs::File::create(&out_tmp)?;
        if is_gz {
            let mut decoder = GzDecoder::new(input);
            std::io::copy(&mut decoder, &mut out)?;
        } else {
            let mut reader = std::io::BufReader::new(input);
            std::io::copy(&mut reader, &mut out)?;
        }
        out.flush()?;
        out.sync_all()?;
        Ok(())
    })();

    if let Err(source) = write_res {
        let _ = std::fs::remove_file(&out_tmp);
        return Err(DownloadError::Io {
            path: out_tmp,
            source,
        });
    }

    std::fs::rename(&out_tmp, dest).map_err(|source| {
        let _ = std::fs::remove_file(&out_tmp);
        DownloadError::Io {
            path: dest.to_path_buf(),
            source,
        }
    })
}

fn custom_cache_filename(url: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in url.bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("custom-{hash:016x}.tzf")
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;

    fn temp_dir(label: &str) -> PathBuf {
        let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "tinyasr-dl-test-{label}-{}-{seq}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn unpacks_gzip_and_plain_files_atomically() {
        let dir = temp_dir("unpack");
        let payload = b"tinyasr test model payload bytes";

        let gz_src = dir.join("model.tzf.gz");
        let mut enc = GzEncoder::new(std::fs::File::create(&gz_src).unwrap(), Compression::fast());
        enc.write_all(payload).unwrap();
        enc.finish().unwrap();

        let gz_dst = dir.join("model.tzf");
        unpack_file_atomically(&gz_src, &gz_dst).expect("unpack gzip");
        assert_eq!(std::fs::read(&gz_dst).unwrap(), payload);

        let plain_src = dir.join("plain.src");
        let plain_dst = dir.join("plain.tzf");
        std::fs::write(&plain_src, payload).unwrap();
        unpack_file_atomically(&plain_src, &plain_dst).expect("copy plain");
        assert_eq!(std::fs::read(&plain_dst).unwrap(), payload);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn offline_mode_rejects_missing_file() {
        let dir = temp_dir("offline");
        let dl = ModelDownloader::new(dir.clone(), true).expect("downloader");
        let err = dl.ensure_file("en-ru-uk.tzf").await.unwrap_err();
        assert!(matches!(err, DownloadError::OfflineMissing { .. }));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
