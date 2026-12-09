//! Downloads a speech model on first use: streamed to `<file>.part`, hashed
//! while it is written, renamed into place only when the SHA-256 matches.

use std::fs::File;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::catalog::{models_dir, SpeechModel};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadError {
    Cancelled,
    /// No network, a refused request or a broken transfer.
    Network(String),
    /// The file arrived but is not the pinned one.
    Corrupt,
    Disk(String),
}

impl std::fmt::Display for DownloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => write!(f, "cancelled"),
            Self::Network(error) => write!(f, "network: {error}"),
            Self::Corrupt => write!(f, "the downloaded file does not match its SHA-256"),
            Self::Disk(error) => write!(f, "disk: {error}"),
        }
    }
}

/// Fetches `model` unless it is already there. `progress` gets the bytes
/// written so far; `cancel` stops the transfer and removes the partial file.
pub fn download(
    model: &SpeechModel,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<(), DownloadError> {
    if model.installed() {
        return Ok(());
    }
    let dir = models_dir().ok_or_else(|| DownloadError::Disk("no home folder".into()))?;
    std::fs::create_dir_all(&dir).map_err(|error| DownloadError::Disk(error.to_string()))?;
    let target = dir.join(model.file);
    let partial = dir.join(format!("{}.part", model.file));
    let result = fetch(model, &partial, cancel, &mut progress);
    match result {
        Ok(()) => std::fs::rename(&partial, &target)
            .map_err(|error| DownloadError::Disk(error.to_string())),
        Err(error) => {
            let _ = std::fs::remove_file(&partial);
            Err(error)
        }
    }
}

fn fetch(
    model: &SpeechModel,
    partial: &std::path::Path,
    cancel: &AtomicBool,
    progress: &mut impl FnMut(u64),
) -> Result<(), DownloadError> {
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(None)
        .build()
        .map_err(|error| DownloadError::Network(error.to_string()))?;
    let mut response = client
        .get(model.url())
        .send()
        .and_then(|response| response.error_for_status())
        .map_err(|error| DownloadError::Network(error.to_string()))?;
    let mut file = File::create(partial).map_err(|error| DownloadError::Disk(error.to_string()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    let mut written = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(DownloadError::Cancelled);
        }
        let read = response
            .read(&mut buffer)
            .map_err(|error| DownloadError::Network(error.to_string()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        file.write_all(&buffer[..read])
            .map_err(|error| DownloadError::Disk(error.to_string()))?;
        written += read as u64;
        progress(written);
    }
    file.sync_all()
        .map_err(|error| DownloadError::Disk(error.to_string()))?;
    if written != model.size_bytes || hex::encode(hasher.finalize()) != model.sha256 {
        return Err(DownloadError::Corrupt);
    }
    Ok(())
}

/// Deletes a downloaded model and gives the space back.
pub fn remove(model: &SpeechModel) -> std::io::Result<()> {
    match model.path() {
        Some(path) if path.exists() => std::fs::remove_file(path),
        _ => Ok(()),
    }
}
