//! The transcribe.cpp engine on one worker thread: the speech model and the
//! VAD load on the first request and are dropped after five idle minutes,
//! giving the memory (and the GPU's) back. Requests run one at a time.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

use transcribe_cpp::{Feature, Model, RunOptions, Session, VadOptions, VadSession};

use crate::catalog::{SpeechModel, VAD};
use crate::phrases::{self, Segment};

const IDLE_UNLOAD: Duration = Duration::from_secs(5 * 60);

/// Text decoded from a stretch of the dictation, and the language heard.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Decoded {
    pub text: String,
    pub language: Option<String>,
}

/// What steers a decode: the language (an ISO code, `None` to detect it)
/// and the person's terms (only models that take a vocabulary get them).
#[derive(Debug, Clone, Default)]
pub struct Hints {
    pub language: Option<String>,
    pub words: Arc<[String]>,
}

/// A live pass: the phrases finished so far, and where the next pass starts
/// (in samples of the audio given).
pub type Live = Option<(Decoded, usize)>;

enum Job {
    Live {
        model: &'static SpeechModel,
        pcm: Vec<f32>,
        hints: Hints,
        reply: Sender<Result<Live, String>>,
    },
    Final {
        model: &'static SpeechModel,
        pcm: Vec<f32>,
        hints: Hints,
        reply: Sender<Result<Decoded, String>>,
    },
    Unload,
    Shutdown(Sender<()>),
}

/// A handle to the worker; cheap to clone.
#[derive(Clone)]
pub struct Engine {
    jobs: Sender<Job>,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        let (jobs, inbox) = mpsc::channel();
        std::thread::Builder::new()
            .name("dcc-speech-engine".into())
            .spawn(move || worker(inbox))
            .expect("spawn the speech engine");
        Self { jobs }
    }

    /// Decodes the phrases already finished in `pcm` (16 kHz mono), if any.
    pub fn live(
        &self,
        model: &'static SpeechModel,
        pcm: Vec<f32>,
        hints: Hints,
    ) -> Receiver<Result<Live, String>> {
        let (reply, answer) = mpsc::channel();
        self.send(
            Job::Live {
                model,
                pcm,
                hints,
                reply: reply.clone(),
            },
            || {
                let _ = reply.send(Err(STOPPED.into()));
            },
        );
        answer
    }

    /// Decodes whatever speech is left in `pcm` at the stop ("" for silence).
    pub fn finish(
        &self,
        model: &'static SpeechModel,
        pcm: Vec<f32>,
        hints: Hints,
    ) -> Receiver<Result<Decoded, String>> {
        let (reply, answer) = mpsc::channel();
        self.send(
            Job::Final {
                model,
                pcm,
                hints,
                reply: reply.clone(),
            },
            || {
                let _ = reply.send(Err(STOPPED.into()));
            },
        );
        answer
    }

    /// Drops the loaded models now (a model removed in Settings).
    pub fn unload(&self) {
        let _ = self.jobs.send(Job::Unload);
    }

    /// Frees the models and ends the worker, waiting for it (at most 2 s).
    /// Call before the app quits: ggml's Metal backend aborts the process at
    /// exit while a model still holds GPU memory.
    pub fn shutdown(&self) {
        let (done, wait) = mpsc::channel();
        if self.jobs.send(Job::Shutdown(done)).is_ok() {
            let _ = wait.recv_timeout(Duration::from_secs(2));
        }
    }

    fn send(&self, job: Job, failed: impl FnOnce()) {
        if self.jobs.send(job).is_err() {
            failed();
        }
    }
}

const STOPPED: &str = "the speech engine stopped";

struct Loaded {
    id: &'static str,
    session: Session,
    /// The model takes `RunOptions::vocabulary`.
    vocabulary: bool,
    _model: Model,
    vad: VadSession,
    _vad_model: Model,
}

fn worker(inbox: Receiver<Job>) {
    let mut loaded: Option<Loaded> = None;
    loop {
        let job = if loaded.is_some() {
            match inbox.recv_timeout(IDLE_UNLOAD) {
                Ok(job) => job,
                Err(RecvTimeoutError::Timeout) => {
                    loaded = None;
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match inbox.recv() {
                Ok(job) => job,
                Err(_) => return,
            }
        };
        match job {
            Job::Unload => loaded = None,
            Job::Shutdown(done) => {
                drop(loaded.take());
                let _ = done.send(());
                return;
            }
            Job::Live {
                model,
                pcm,
                hints,
                reply,
            } => {
                let result = load(&mut loaded, model).and_then(|current| {
                    let segments = speech(current, &pcm)?;
                    let Some((range, resume)) = phrases::finished(&segments, pcm.len()) else {
                        return Ok(None);
                    };
                    Ok(Some((decode(current, model, &pcm[range], hints)?, resume)))
                });
                let _ = reply.send(result);
            }
            Job::Final {
                model,
                pcm,
                hints,
                reply,
            } => {
                let result = load(&mut loaded, model).and_then(|current| {
                    let segments = speech(current, &pcm)?;
                    match phrases::remaining(&segments, pcm.len()) {
                        Some(range) => decode(current, model, &pcm[range], hints),
                        None => Ok(Decoded::default()),
                    }
                });
                let _ = reply.send(result);
            }
        }
    }
}

fn load<'a>(
    loaded: &'a mut Option<Loaded>,
    model: &'static SpeechModel,
) -> Result<&'a mut Loaded, String> {
    if loaded.as_ref().map(|current| current.id) != Some(model.id) {
        *loaded = None;
        let weights = Model::load(model.path().ok_or("no home folder")?)
            .map_err(|error| error.to_string())?;
        let session = weights.session().map_err(|error| error.to_string())?;
        let vad_model =
            Model::load(VAD.path().ok_or("no home folder")?).map_err(|error| error.to_string())?;
        let vad = vad_model.vad_session().map_err(|error| error.to_string())?;
        *loaded = Some(Loaded {
            id: model.id,
            session,
            vocabulary: weights.supports(Feature::Vocabulary),
            _model: weights,
            vad,
            _vad_model: vad_model,
        });
    }
    Ok(loaded.as_mut().expect("loaded above"))
}

fn speech(current: &mut Loaded, pcm: &[f32]) -> Result<Vec<Segment>, String> {
    if pcm.is_empty() {
        return Ok(Vec::new());
    }
    let result = current
        .vad
        .run(pcm, &VadOptions::default())
        .map_err(|error| error.to_string())?;
    Ok(result
        .segments
        .iter()
        .map(|segment| {
            (
                segment.start_sample.max(0) as usize,
                segment.end_sample.max(0) as usize,
            )
        })
        .collect())
}

fn decode(
    current: &mut Loaded,
    model: &SpeechModel,
    pcm: &[f32],
    hints: Hints,
) -> Result<Decoded, String> {
    let options = RunOptions {
        language: hints.language.clone().filter(|_| model.takes_language),
        vocabulary: if current.vocabulary {
            hints.words.to_vec()
        } else {
            Vec::new()
        },
        ..RunOptions::default()
    };
    let result = current
        .session
        .run(pcm, &options)
        .map_err(|error| error.to_string())?;
    Ok(Decoded {
        text: result.text.trim().to_string(),
        language: result.language.or(hints.language),
    })
}
