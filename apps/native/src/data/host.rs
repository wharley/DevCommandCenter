//! The backend in this process (`dcc_server::host`) when no desktop serves
//! the API: sessions and their agents, the terminals, the agents' MCP and
//! Browser, computer use, keep-awake, the relay and the API itself. It starts
//! at boot on a runtime of its own, off the UI thread; the windows reach it
//! through the same loopback API as the desktop's. `DCC_NATIVE_HOST=0` never
//! hosts (a desktop started later then serves).

use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use dcc_server::host::{Host, HostConfig};
use dcc_server::named_events::NamedEvents;
use dcc_tauri::app_events::{AppEmitter, AppEvents};

use crate::data::desktop_api::DesktopApi;

struct Hosted {
    host: Host,
    runtime: tokio::runtime::Runtime,
}

static HOSTED: OnceLock<Hosted> = OnceLock::new();

/// The windows read the API; nothing listens for events by name.
struct Quiet;

impl AppEmitter for Quiet {
    fn emit(&self, _event: &str, _payload: serde_json::Value) -> Result<(), String> {
        Ok(())
    }
}

/// Hosts unless a desktop already answers on the port (or it is turned off).
/// The plugin's backend answering there steps aside first.
pub fn start() {
    if cfg!(test) || std::env::var("DCC_NATIVE_HOST").as_deref() == Ok("0") {
        return;
    }
    std::thread::Builder::new()
        .name("dcc-host".into())
        .spawn(|| {
            let api_answers = DesktopApi::load().is_some_and(|api| api.get("/").is_ok());
            if !hosts(api_answers, plugin_backend_left) {
                eprintln!("[dcc-native] the desktop serves the API; not hosting");
                return;
            }
            let runtime = match tokio::runtime::Builder::new_multi_thread()
                .thread_name("dcc-server")
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    eprintln!("[dcc-native] no runtime for the backend: {error}");
                    return;
                }
            };
            match runtime.block_on(Host::start(config())) {
                Ok(host) => {
                    if let Err(error) = &host.daemon {
                        eprintln!("[dcc-native] dccd unavailable: {error}");
                    }
                    // The files of conversations that are gone.
                    let entered = runtime.enter();
                    dcc_server::http_api::sweep_attachments(&crate::data::loader::database_path());
                    drop(entered);
                    let _ = HOSTED.set(Hosted { host, runtime });
                }
                Err(error) => eprintln!("[dcc-native] the backend did not start: {error}"),
            }
        })
        .map(drop)
        .unwrap_or_else(|error| eprintln!("[dcc-native] no thread for the backend: {error}"));
}

/// Whether this app hosts: when nothing answers on the port, or when what
/// answers is the plugin's backend, which then leaves (asked only then).
fn hosts(api_answers: bool, plugin_backend_left: impl FnOnce() -> bool) -> bool {
    !api_answers || plugin_backend_left()
}

/// A Claude Code or Codex session with the DCC plugin started
/// `dcc serve --plugin` before the app opened: it leaves, and the plugin then
/// uses this app's backend (`dcc_server::plugin_serve_mark`).
fn plugin_backend_left() -> bool {
    let Ok(config) = dcc_server::http_config::HttpConfig::load() else {
        return false;
    };
    let left = dcc_server::plugin_serve_mark::ask_to_leave(&app_data_dir(), config.port);
    if left {
        eprintln!("[dcc-native] the plugin's backend was asked to leave; hosting");
    }
    left
}

fn app_data_dir() -> PathBuf {
    crate::data::loader::database_path()
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn config() -> HostConfig {
    let app_data_dir = app_data_dir();
    HostConfig {
        app_data_dir: app_data_dir.clone(),
        resource_dir: resource_dir(),
        dev: cfg!(debug_assertions),
        events: NamedEvents(Arc::new(Quiet)),
        session_bus: None,
        task_events: AppEvents::silent(),
        prepare_database: None,
        // The menu bar's ☕ reads the hold through the API.
        keep_awake_listener: Box::new(|_| {}),
        shortcuts: shortcuts(&app_data_dir),
        restart: Arc::new(relaunch),
        plugin: false,
        windowless: false,
    }
}

/// The quick composer's journal and key (macOS only, like the desktop's).
fn shortcuts(
    app_data_dir: &std::path::Path,
) -> Option<Arc<dyn dcc_server::http_api::DesktopShortcuts>> {
    #[cfg(target_os = "macos")]
    match crate::data::host_shortcuts::HostShortcuts::open(app_data_dir) {
        Ok(shortcuts) => return Some(Arc::new(shortcuts)),
        Err(error) => eprintln!("[dcc-native] quick composer journal unavailable: {error}"),
    }
    let _ = app_data_dir;
    None
}

/// The bundle's `Contents/Resources`, beside `Contents/MacOS/dcc-native`.
fn resource_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let resources = exe.parent()?.parent()?.join("Resources");
    resources.is_dir().then_some(resources)
}

/// `restart_dcc`: a new copy of this app, then this one leaves.
fn relaunch() {
    shutdown();
    crate::data::voice::shutdown();
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).spawn();
    }
    std::process::exit(0);
}

/// The backend this process hosts, once it started.
pub fn current() -> Option<&'static Host> {
    HOSTED.get().map(|hosted| &hosted.host)
}

/// Runs `future` on the backend's runtime; `None` when not hosting.
pub fn block_on<F: Future>(future: F) -> Option<F::Output> {
    HOSTED
        .get()
        .map(|hosted| hosted.runtime.handle().block_on(future))
}

/// Starts `future` on the backend's runtime without waiting; `false` when
/// not hosting.
pub fn spawn<F>(future: F) -> bool
where
    F: Future<Output = ()> + Send + 'static,
{
    HOSTED
        .get()
        .map(|hosted| drop(hosted.runtime.spawn(future)))
        .is_some()
}

/// Phones are not notified while the person is looking at this window.
pub fn set_focused(focused: bool) {
    if let Some(remote) = current().and_then(|host| host.remote.as_ref()) {
        remote.set_desktop_focused(focused);
    }
}

/// Before the app quits: the shells, the agents' MCP and the sidecar.
pub fn shutdown() {
    if let Some(host) = current() {
        host.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::hosts;
    use std::cell::Cell;

    #[test]
    fn hosts_alone_or_after_the_plugins_backend_leaves() {
        let asked = Cell::new(false);
        assert!(hosts(false, || {
            asked.set(true);
            false
        }));
        assert!(!asked.get(), "nothing answers: nobody to ask");
        assert!(hosts(true, || true));
        assert!(!hosts(true, || false), "the desktop answers: it stays");
    }
}
