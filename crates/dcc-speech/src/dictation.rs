//! One dictation: the microphone running, the phrases decoded as each one
//! ends (the live text), and the rest decoded at the stop.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::catalog::SpeechModel;
use crate::engine::{Engine, Hints};
use crate::mic::{MicError, Recorder, Recording};
use crate::phrases::join;
use crate::vocabulary::{self, Term};

/// How often the live text looks for a finished phrase.
const LIVE_EVERY: Duration = Duration::from_millis(700);
/// The longest dictation (the mockup's 5 min); the caller stops at it.
pub const MAX_DURATION: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
struct Heard {
    /// The phrases decoded so far.
    text: String,
    /// Where the next pass starts, in 16 kHz samples.
    offset: usize,
    /// The language the first phrase was heard in (auto-detect).
    language: Option<String>,
    error: Option<String>,
}

pub struct Dictation {
    recording: Arc<Mutex<Recording>>,
    heard: Arc<Mutex<Heard>>,
    stop_live: Arc<AtomicBool>,
    live: Option<JoinHandle<()>>,
    engine: Engine,
    model: &'static SpeechModel,
    terms: Arc<[Term]>,
}

impl Dictation {
    /// Opens the microphone and starts the live text. `language`: an ISO
    /// code, or `None` to detect it from the first phrase; `terms`: the
    /// person's vocabulary (steers the model, corrects the text).
    pub fn start(
        engine: Engine,
        model: &'static SpeechModel,
        language: Option<String>,
        terms: Vec<Term>,
    ) -> Result<Self, MicError> {
        let terms: Arc<[Term]> = vocabulary::normalize(&terms).into();
        let recording = Arc::new(Mutex::new(Recorder::start()?));
        let heard = Arc::new(Mutex::new(Heard {
            language,
            ..Heard::default()
        }));
        let stop_live = Arc::new(AtomicBool::new(false));
        let live = {
            let (recording, heard, stop_live, engine, terms) = (
                recording.clone(),
                heard.clone(),
                stop_live.clone(),
                engine.clone(),
                terms.clone(),
            );
            std::thread::Builder::new()
                .name("dcc-speech-live".into())
                .spawn(move || live_loop(recording, heard, stop_live, engine, model, terms))
                .map_err(|error| MicError::Failed(error.to_string()))?
        };
        Ok(Self {
            recording,
            heard,
            stop_live,
            live: Some(live),
            engine,
            model,
            terms,
        })
    }

    /// The live text: phrases already decoded.
    pub fn text(&self) -> String {
        self.heard
            .lock()
            .map(|heard| heard.text.clone())
            .unwrap_or_default()
    }

    /// A live pass that failed (the model missing, the engine stopped).
    pub fn error(&self) -> Option<String> {
        self.heard.lock().ok().and_then(|heard| heard.error.clone())
    }

    pub fn level(&self) -> f32 {
        self.recording
            .lock()
            .map(|recording| recording.level())
            .unwrap_or(0.0)
    }

    pub fn elapsed(&self) -> Duration {
        self.recording
            .lock()
            .map(|recording| recording.elapsed())
            .unwrap_or_default()
    }

    /// The system handed the microphone back muted (macOS privacy).
    pub fn looks_denied(&self) -> bool {
        self.recording
            .lock()
            .is_ok_and(|recording| recording.looks_denied())
    }

    /// Stops the microphone and decodes the rest: the whole text arrives on
    /// the receiver (empty when nothing was said).
    pub fn finish(mut self) -> Receiver<Result<String, String>> {
        self.stop_live_text();
        let (reply, answer) = mpsc::channel();
        let (recording, heard, engine, model, terms) = (
            self.recording.clone(),
            self.heard.clone(),
            self.engine.clone(),
            self.model,
            self.terms.clone(),
        );
        std::thread::spawn(move || {
            let (offset, language, done) = heard
                .lock()
                .map(|heard| (heard.offset, heard.language.clone(), heard.text.clone()))
                .unwrap_or_default();
            let tail = recording
                .lock()
                .map(|mut recording| {
                    recording.stop();
                    recording.snapshot_from(offset)
                })
                .unwrap_or_default();
            let result = engine
                .finish(model, tail, hints(language, &terms))
                .recv()
                .unwrap_or_else(|_| Err("the speech engine stopped".into()))
                .map(|rest| join(&done, &vocabulary::correct(&rest.text, &terms)));
            let _ = reply.send(result);
        });
        answer
    }

    fn stop_live_text(&mut self) {
        self.stop_live.store(true, Ordering::Relaxed);
        if let Some(live) = self.live.take() {
            let _ = live.join();
        }
    }
}

impl Drop for Dictation {
    /// Cancel (Esc): the microphone stops and nothing is decoded.
    fn drop(&mut self) {
        self.stop_live_text();
        if let Ok(mut recording) = self.recording.lock() {
            recording.stop();
        }
    }
}

fn live_loop(
    recording: Arc<Mutex<Recording>>,
    heard: Arc<Mutex<Heard>>,
    stop: Arc<AtomicBool>,
    engine: Engine,
    model: &'static SpeechModel,
    terms: Arc<[Term]>,
) {
    loop {
        std::thread::sleep(LIVE_EVERY);
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Some((offset, language)) = heard
            .lock()
            .ok()
            .map(|heard| (heard.offset, heard.language.clone()))
        else {
            return;
        };
        let tail = match recording.lock() {
            Ok(recording) => recording.snapshot_from(offset),
            Err(_) => return,
        };
        let answer = engine.live(model, tail, hints(language, &terms)).recv();
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Ok(mut heard) = heard.lock() else { return };
        match answer {
            Ok(Ok(Some((decoded, resume)))) => {
                heard.text = join(&heard.text, &vocabulary::correct(&decoded.text, &terms));
                heard.offset = offset + resume;
                if heard.language.is_none() {
                    heard.language = decoded.language;
                }
            }
            Ok(Ok(None)) => {}
            Ok(Err(error)) => heard.error = Some(error),
            Err(_) => return,
        }
    }
}

fn hints(language: Option<String>, terms: &[Term]) -> Hints {
    Hints {
        language,
        words: vocabulary::recognition_words(terms).into(),
    }
}
