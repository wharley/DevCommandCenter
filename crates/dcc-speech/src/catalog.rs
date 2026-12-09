//! The speech models offered: handy-computer's GGUF conversions for
//! transcribe.cpp, pinned by revision and hash (the same files Orca pins).

use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpeechModel {
    pub id: &'static str,
    pub label: &'static str,
    repository: &'static str,
    revision: &'static str,
    pub file: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
    /// Whether the model honours the language hint (Parakeet ignores it).
    pub takes_language: bool,
}

impl SpeechModel {
    pub fn url(&self) -> String {
        format!(
            "https://huggingface.co/{}/resolve/{}/{}?download=true",
            self.repository, self.revision, self.file
        )
    }

    /// Where the downloaded model lives: `~/.dcc/voice/models/<file>`.
    pub fn path(&self) -> Option<PathBuf> {
        models_dir().map(|dir| dir.join(self.file))
    }

    /// Downloaded and complete (the hash was checked before the rename).
    pub fn installed(&self) -> bool {
        self.path()
            .and_then(|path| std::fs::metadata(path).ok())
            .is_some_and(|meta| meta.len() == self.size_bytes)
    }
}

pub fn models_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|home| home.join(".dcc").join("voice").join("models"))
}

/// Whisper large-v3 turbo: fewest errors in Portuguese in Orca's bench
/// (8.5% on FLEURS pt) and loads in under a second on an M3.
pub const DEFAULT_MODEL: &SpeechModel = &MODELS[0];

pub const MODELS: [SpeechModel; 2] = [
    SpeechModel {
        id: "whisper-large-v3-turbo",
        label: "Whisper large-v3 turbo",
        repository: "handy-computer/whisper-large-v3-turbo-gguf",
        revision: "5eaf945c7978e564bae5b28a5b1639dd93c2bfb1",
        file: "whisper-large-v3-turbo-Q8_0.gguf",
        size_bytes: 886_381_760,
        sha256: "b2e30cc286bc9f3aba4db9099fc7403543497c05ce7100d0d83091ddfd25a183",
        takes_language: true,
    },
    // About three times faster than turbo, more errors in Portuguese (11.3%).
    SpeechModel {
        id: "parakeet-tdt-0.6b-v3",
        label: "Parakeet v3",
        repository: "handy-computer/parakeet-tdt-0.6b-v3-gguf",
        revision: "85ac09ea12fc4b1112fa76810059364bc6adc9de",
        file: "parakeet-tdt-0.6b-v3-Q8_0.gguf",
        size_bytes: 739_508_576,
        sha256: "5859f77944efcd8eafa23a6350731960b2b55b2203df51f319665c807d802cc7",
        takes_language: false,
    },
];

/// Silero VAD (MIT): finds the pauses, so each phrase decodes as it ends and
/// silence never reaches the model (Whisper makes words up from silence).
/// A helper, downloaded with the first model; never offered on its own.
pub const VAD: SpeechModel = SpeechModel {
    id: "silero-vad-v6.2",
    label: "Silero VAD",
    repository: "handy-computer/silero-vad-v6.2-gguf",
    revision: "97bbd75179f535e4708bccdf61e9278b8b60dfc7",
    file: "silero-vad-v6.2-F32.gguf",
    size_bytes: 1_241_056,
    sha256: "0d871a800c420fdd5d1b17a3aea4296d1c39608f0ff4a9295eb76457eb1c88e6",
    takes_language: false,
};

pub fn model(id: &str) -> Option<&'static SpeechModel> {
    MODELS.iter().find(|model| model.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_model_is_pinned_to_a_revision_and_a_hash() {
        for model in MODELS.iter().chain([&VAD]) {
            assert_eq!(model.sha256.len(), 64, "{}", model.id);
            assert_eq!(model.revision.len(), 40, "{}", model.id);
            assert!(model.url().contains(model.revision));
            assert!(model
                .url()
                .starts_with("https://huggingface.co/handy-computer/"));
        }
        assert_eq!(model("whisper-large-v3-turbo"), Some(DEFAULT_MODEL));
    }
}
