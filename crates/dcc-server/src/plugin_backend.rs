//! DCC's backend for the plugin (`plugin_mcp`, the host's hooks): the one
//! answering the local API (the app, or a `dcc serve`), else one started
//! here, `dcc serve --plugin`, which then outlives the host's session. Two
//! sessions starting at once start two; the second sees the first own the
//! data folder and leaves (`headless_host::refusal`).

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::http_config::HttpConfig;

/// The backend opens its database and memory first; give it this long.
const START_WAIT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(250);
/// A review runs a model turn: minutes, not seconds.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20 * 60);

pub struct Backend {
    base_url: String,
    api_key: String,
    http: reqwest::blocking::Client,
}

impl Backend {
    /// The backend answering now, or the one this starts.
    pub fn connect() -> Result<Self, String> {
        let config = HttpConfig::load().map_err(|error| format!("DCC's settings: {error}"))?;
        if !config.enabled {
            return Err("DCC's local API is turned off (~/.dcc/http-config.json)".into());
        }
        let port = config.port;
        if !crate::host::api_answers_on(port) {
            start_plugin_server()?;
            let started = Instant::now();
            while !crate::host::api_answers_on(port) {
                if started.elapsed() > START_WAIT {
                    return Err(format!(
                        "DCC did not start within {}s; see {}",
                        START_WAIT.as_secs(),
                        log_path().display()
                    ));
                }
                std::thread::sleep(POLL);
            }
        }
        let http = reqwest::blocking::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|error| error.to_string())?;
        Ok(Self {
            base_url: format!("http://127.0.0.1:{port}"),
            api_key: config.api_key,
            http,
        })
    }

    /// The backend answering now, for a request that must not wait (a hook):
    /// none when nothing answers, and no request lasts beyond `timeout`.
    pub fn running(timeout: Duration) -> Option<Self> {
        let config = HttpConfig::load().ok().filter(|config| config.enabled)?;
        if !crate::host::api_answers_on(config.port) {
            return None;
        }
        let http = reqwest::blocking::Client::builder()
            .timeout(timeout)
            .build()
            .ok()?;
        Some(Self {
            base_url: format!("http://127.0.0.1:{}", config.port),
            api_key: config.api_key,
            http,
        })
    }

    pub fn post(&self, path: &str, body: &Value) -> Result<Value, String> {
        let response = self
            .http
            .post(format!("{}{path}", self.base_url))
            .header("X-API-Key", &self.api_key)
            .json(body)
            .send()
            .map_err(|error| format!("DCC did not answer: {error}"))?;
        let status = response.status();
        let value: Value = response.json().unwrap_or(Value::Null);
        if status.is_success() {
            return Ok(value);
        }
        let message = value
            .get("error")
            .and_then(|error| error.as_str().or_else(|| error.get("message")?.as_str()))
            .map(str::to_string)
            .unwrap_or_else(|| value.to_string());
        Err(format!("DCC answered {status}: {message}"))
    }
}

/// Starts the backend when nothing answers, without waiting for it: the
/// host's session goes on, and the next hook or tool finds it up.
pub fn wake() {
    let Ok(config) = HttpConfig::load() else {
        return;
    };
    if config.enabled && !crate::host::api_answers_on(config.port) {
        if let Err(error) = start_plugin_server() {
            eprintln!("[DCC] {error}");
        }
    }
}

/// `dcc serve --plugin` on its own, out of the host's process group so the
/// host closing its session does not take it along.
fn start_plugin_server() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let log = log_path();
    if let Some(folder) = log.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .map_err(|error| format!("{}: {error}", log.display()))?;
    let err = out.try_clone().map_err(|error| error.to_string())?;
    let mut command = Command::new(exe);
    command
        .args(["serve", "--plugin"])
        .stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
        .spawn()
        .map(drop)
        .map_err(|error| format!("could not start DCC: {error}"))
}

fn log_path() -> PathBuf {
    crate::daemon_client::default_app_data_dir()
        .join("logs")
        .join("plugin-serve.log")
}
