//! Voice dictation: its settings (`voice.json`), the one engine the whole
//! app shares, and the model download (on first use, with progress, from
//! the pinned Hugging Face files; the SHA-256 is checked before use).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use dcc_speech::{DEFAULT_MODEL, Engine, MODELS, SpeechModel, VAD, download};
use serde::{Deserialize, Serialize};

use crate::i18n::Locale;

const FILE_NAME: &str = "voice.json";

/// How ⌘⇧D starts a dictation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Shortcut {
    /// A tap toggles; holding talks while held (Orca and T3 Code).
    #[default]
    Both,
    Tap,
    Hold,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VoiceSettings {
    pub model: String,
    /// "app" (the app's language), "auto" or an ISO code.
    pub language: String,
    pub shortcut: Shortcut,
    /// The person's vocabulary: steers the model and corrects the text.
    pub terms: Vec<dcc_speech::vocabulary::Term>,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            model: DEFAULT_MODEL.id.to_string(),
            // Not "auto": code words in Portuguese speech make Whisper hear
            // English (measured 2026-12-09); the app's language is the guess.
            language: "app".to_string(),
            shortcut: Shortcut::Both,
            terms: Vec::new(),
        }
    }
}

impl VoiceSettings {
    pub fn load() -> Self {
        std::fs::read_to_string(crate::prefs::native_file(FILE_NAME))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(crate::prefs::native_file(FILE_NAME), text);
        }
    }

    pub fn model(&self) -> &'static SpeechModel {
        dcc_speech::catalog::model(&self.model).unwrap_or(DEFAULT_MODEL)
    }

    /// The language hint for the engine: `None` lets it detect.
    pub fn language_code(&self, locale: Locale) -> Option<String> {
        match self.language.as_str() {
            "auto" => None,
            "app" | "" => Some(
                match locale {
                    Locale::PtBr => "pt",
                    Locale::En => "en",
                }
                .to_string(),
            ),
            code => Some(code.to_string()),
        }
    }
}

static ENGINE: OnceLock<Engine> = OnceLock::new();

/// The app-wide engine, started on the first dictation.
pub fn engine() -> &'static Engine {
    ENGINE.get_or_init(Engine::new)
}

/// Before the app exits: a model left loaded aborts the process at exit
/// (ggml's Metal backend), so it is freed first. Nothing to do when no
/// dictation ever ran.
pub fn shutdown() {
    if let Some(engine) = ENGINE.get() {
        engine.shutdown();
    }
}

/// Both files a dictation needs on disk.
pub fn ready(model: &SpeechModel) -> bool {
    model.installed() && VAD.installed()
}

/// A model download running in the background, shared by every composer.
#[derive(Clone)]
pub struct Download {
    pub model: &'static SpeechModel,
    written: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    outcome: Arc<Mutex<Option<Result<(), download::DownloadError>>>>,
}

impl Download {
    /// Bytes on disk so far and the total (the model plus the VAD).
    pub fn progress(&self) -> (u64, u64) {
        (
            self.written.load(Ordering::Relaxed),
            self.model.size_bytes + if VAD.installed() { 0 } else { VAD.size_bytes },
        )
    }

    pub fn outcome(&self) -> Option<Result<(), download::DownloadError>> {
        self.outcome.lock().ok().and_then(|outcome| outcome.clone())
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

fn current() -> &'static Mutex<Option<Download>> {
    static CURRENT: OnceLock<Mutex<Option<Download>>> = OnceLock::new();
    CURRENT.get_or_init(Default::default)
}

/// The running (or last finished) download.
pub fn download_state() -> Option<Download> {
    current().lock().ok().and_then(|current| current.clone())
}

/// Forgets a finished or cancelled download (its strip goes away).
pub fn clear_download() {
    if let Ok(mut current) = current().lock() {
        if current
            .as_ref()
            .is_some_and(|download| download.outcome().is_some())
        {
            *current = None;
        }
    }
}

/// Starts downloading `model` (and the VAD) unless one is already running.
pub fn start_download(model: &'static SpeechModel) -> Download {
    let mut slot = current().lock().expect("voice download lock");
    if let Some(running) = slot
        .as_ref()
        .filter(|download| download.outcome().is_none())
    {
        return running.clone();
    }
    let started = Download {
        model,
        written: Arc::default(),
        cancel: Arc::default(),
        outcome: Arc::default(),
    };
    *slot = Some(started.clone());
    let task = started.clone();
    std::thread::Builder::new()
        .name("dcc-voice-download".into())
        .spawn(move || {
            let vad_bytes = if VAD.installed() { 0 } else { VAD.size_bytes };
            let mut result = download::download(&VAD, &task.cancel, |n| {
                task.written.store(n, Ordering::Relaxed);
            });
            if result.is_ok() {
                result = download::download(task.model, &task.cancel, |n| {
                    task.written.store(vad_bytes + n, Ordering::Relaxed);
                });
            }
            if let Ok(mut outcome) = task.outcome.lock() {
                *outcome = Some(result);
            }
        })
        .expect("spawn the voice download");
    started
}

/// The models Settings › Voz lists.
pub fn models() -> &'static [SpeechModel] {
    &MODELS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_follows_the_app_unless_set() {
        let settings = VoiceSettings::default();
        assert_eq!(settings.language_code(Locale::PtBr).as_deref(), Some("pt"));
        assert_eq!(settings.language_code(Locale::En).as_deref(), Some("en"));
        let auto = VoiceSettings {
            language: "auto".into(),
            ..VoiceSettings::default()
        };
        assert_eq!(auto.language_code(Locale::PtBr), None);
        let broken: VoiceSettings = serde_json::from_str(r#"{"model":"gone"}"#).unwrap();
        assert_eq!(broken.model().id, DEFAULT_MODEL.id);
        assert_eq!(broken.shortcut, Shortcut::Both);
    }
}
