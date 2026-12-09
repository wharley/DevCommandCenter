//! The microphone: one capture at a time on its own thread (the audio stream
//! stays on the thread that built it), mono at the device's rate, with a live
//! level for the waveform. `stop` hands back 16 kHz audio for the model.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::resample::{resample, to_mono};
use crate::SAMPLE_RATE;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MicError {
    /// No input device at all.
    NoDevice,
    /// The system refused the microphone (macOS Privacy settings).
    Denied,
    Failed(String),
}

impl std::fmt::Display for MicError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoDevice => write!(f, "no microphone"),
            Self::Denied => write!(f, "microphone access denied"),
            Self::Failed(error) => write!(f, "{error}"),
        }
    }
}

pub struct Recorder;

impl Recorder {
    /// The default input's name, for Settings.
    pub fn default_device_name() -> Option<String> {
        let device = cpal::default_host().default_input_device()?;
        device
            .description()
            .ok()
            .map(|description| description.name().to_string())
    }

    /// Starts capturing: the default input first, then any other input if
    /// that one does not come up in a few seconds (an empty headphone jack
    /// can be the default and never start).
    /// Blocks while the system's permission prompt is open: call it off the
    /// UI thread.
    pub fn start() -> Result<Recording, MicError> {
        crate::permission::ensure()?;
        let host = cpal::default_host();
        let default = host
            .default_input_device()
            .and_then(|device| device.description().ok())
            .map(|description| description.name().to_string());
        let mut names: Vec<Option<String>> = vec![None];
        if let Ok(devices) = host.input_devices() {
            for device in devices {
                let Ok(description) = device.description() else {
                    continue;
                };
                let name = description.name().to_string();
                if Some(&name) != default.as_ref() && !names.contains(&Some(name.clone())) {
                    names.push(Some(name));
                }
            }
        }
        let mut last = MicError::NoDevice;
        for name in names {
            match Self::start_on(name) {
                Ok(recording) => return Ok(recording),
                Err(MicError::Denied) => return Err(MicError::Denied),
                Err(error) => last = error,
            }
        }
        Err(last)
    }

    /// One input by name (`None`: the default). A start that hangs is left
    /// behind on its own thread; it stops itself once it notices nobody
    /// holds its stop handle.
    fn start_on(name: Option<String>) -> Result<Recording, MicError> {
        let samples = Arc::new(Mutex::new(Vec::<f32>::new()));
        let level = Arc::new(AtomicU32::new(0));
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<u32, MicError>>(1);
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let thread = {
            let samples = samples.clone();
            let level = level.clone();
            std::thread::Builder::new()
                .name("dcc-speech-mic".into())
                .spawn(move || capture(name, samples, level, ready_tx, stop_rx))
                .map_err(|error| MicError::Failed(error.to_string()))?
        };
        let rate = match ready_rx.recv_timeout(START_TIMEOUT) {
            Ok(result) => result?,
            Err(_) => return Err(MicError::Failed("the microphone did not start".into())),
        };
        Ok(Recording {
            samples,
            level,
            rate,
            started: Instant::now(),
            stop: Some(stop_tx),
            thread: Some(thread),
        })
    }
}

const START_TIMEOUT: Duration = Duration::from_secs(3);

fn capture(
    name: Option<String>,
    samples: Arc<Mutex<Vec<f32>>>,
    level: Arc<AtomicU32>,
    ready: mpsc::SyncSender<Result<u32, MicError>>,
    stop: mpsc::Receiver<()>,
) {
    let host = cpal::default_host();
    let device = match &name {
        None => host.default_input_device(),
        Some(name) => host.input_devices().ok().and_then(|mut devices| {
            devices.find(|device| {
                device
                    .description()
                    .is_ok_and(|description| description.name() == name)
            })
        }),
    };
    let Some(device) = device else {
        let _ = ready.send(Err(MicError::NoDevice));
        return;
    };
    let supported = match device.default_input_config() {
        Ok(config) => config,
        Err(error) => {
            let _ = ready.send(Err(classify(error)));
            return;
        }
    };
    let channels = supported.channels() as usize;
    let rate = supported.sample_rate();
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let mut meter = crate::meter::Meter::default();
    let mut sink = move |mono: Vec<f32>| {
        let rms = (mono.iter().map(|s| s * s).sum::<f32>() / mono.len().max(1) as f32).sqrt();
        level.store(meter.push(rms).to_bits(), Ordering::Relaxed);
        if let Ok(mut all) = samples.lock() {
            all.extend_from_slice(&mono);
        }
    };
    let error = |error: cpal::Error| eprintln!("[dcc-speech] microphone: {error}");
    let stream = match format {
        cpal::SampleFormat::F32 => device.build_input_stream::<f32, _, _>(
            config,
            move |data, _| sink(to_mono(data, channels)),
            error,
            Some(START_TIMEOUT),
        ),
        cpal::SampleFormat::I16 => device.build_input_stream::<i16, _, _>(
            config,
            move |data, _| {
                let floats: Vec<f32> = data.iter().map(|s| *s as f32 / 32768.0).collect();
                sink(to_mono(&floats, channels))
            },
            error,
            Some(START_TIMEOUT),
        ),
        cpal::SampleFormat::U16 => device.build_input_stream::<u16, _, _>(
            config,
            move |data, _| {
                let floats: Vec<f32> = data
                    .iter()
                    .map(|s| (*s as f32 - 32768.0) / 32768.0)
                    .collect();
                sink(to_mono(&floats, channels))
            },
            error,
            Some(START_TIMEOUT),
        ),
        other => {
            let _ = ready.send(Err(MicError::Failed(format!(
                "unsupported format {other:?}"
            ))));
            return;
        }
    };
    let stream = match stream {
        Ok(stream) => stream,
        Err(error) => {
            let _ = ready.send(Err(classify(error)));
            return;
        }
    };
    if let Err(error) = stream.play() {
        let _ = ready.send(Err(classify(error)));
        return;
    }
    let _ = ready.send(Ok(rate));
    // Parked until `stop` (or the Recording is dropped); the stream ends here.
    let _ = stop.recv();
    drop(stream);
}

fn classify(error: cpal::Error) -> MicError {
    let text = error.to_string();
    if matches!(error.kind(), cpal::ErrorKind::PermissionDenied) {
        MicError::Denied
    } else if matches!(error.kind(), cpal::ErrorKind::DeviceNotAvailable) {
        MicError::NoDevice
    } else {
        MicError::Failed(text)
    }
}

pub struct Recording {
    samples: Arc<Mutex<Vec<f32>>>,
    level: Arc<AtomicU32>,
    rate: u32,
    started: Instant,
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Recording {
    /// The latest buffer's loudness (RMS, 0..1), for the waveform.
    /// The waveform's level, 0–1 (see `meter`).
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// Everything heard so far at 16 kHz, without stopping (partial text).
    pub fn snapshot(&self) -> Vec<f32> {
        self.snapshot_from(0)
    }

    /// What was heard from `from` (in 16 kHz samples) on, at 16 kHz.
    pub fn snapshot_from(&self, from: usize) -> Vec<f32> {
        let first = (from as u64 * self.rate as u64 / SAMPLE_RATE as u64) as usize;
        let raw = self
            .samples
            .lock()
            .map(|all| all.get(first..).map(<[f32]>::to_vec).unwrap_or_default())
            .unwrap_or_default();
        resample(&raw, self.rate, SAMPLE_RATE)
    }

    /// macOS hands a refused microphone pure digital silence instead of an
    /// error; a real one always has a noise floor.
    pub fn looks_denied(&self) -> bool {
        let all = self
            .samples
            .lock()
            .map(|all| all.clone())
            .unwrap_or_default();
        all.len() as u32 >= self.rate && all.iter().all(|sample| *sample == 0.0)
    }

    /// Stops the microphone; what was heard stays readable.
    pub fn stop(&mut self) {
        self.finish();
    }

    fn finish(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.finish();
    }
}
