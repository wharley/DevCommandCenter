//! Voice dictation for the composer: the microphone, the speech models
//! (downloaded on first use, pinned by revision and SHA-256) and a local
//! transcribe.cpp engine. Nothing leaves the computer.

pub mod catalog;
pub mod dictation;
pub mod download;
pub mod engine;
pub mod meter;
pub mod mic;
pub mod permission;
pub mod phrases;
pub mod resample;
pub mod vocabulary;

pub use catalog::{SpeechModel, DEFAULT_MODEL, MODELS, VAD};
pub use dictation::Dictation;
pub use engine::{Decoded, Engine};
pub use mic::{Recorder, Recording};

/// The rate every model takes: mono f32 in [-1, 1] at 16 kHz.
pub const SAMPLE_RATE: u32 = 16_000;
