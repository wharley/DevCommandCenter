//! Each paired machine's tasks as it last listed them, and whether it is
//! answering: the task list joins them to this Mac's own
//! (`docs/PLANO_TAREFAS_NA_MAQUINA.md`, F3–F4). The server here follows the
//! machines, once for every reader (`dcc_server::http_api::machine_lists`);
//! this reads its `GET /api/v1/machine-lists` again on each
//! `event: machine-lists` of its stream, and every 30 s while it is quiet.
//! At launch the lists the server kept on disk show at once, as connecting.

use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, OnceLock, Weak};
use std::thread;
use std::time::{Duration, Instant};

use dcc_server::task_list::TaskList;
use futures::channel::mpsc::UnboundedSender;
use serde::Deserialize;

use super::desktop_api::{DesktopApi, LIFECYCLE_STREAM};
use super::sse::{Body, SseFrames};

/// Read again at least this often.
const EVERY: Duration = Duration::from_secs(30);
/// The server here, not answering yet, is tried again after this.
const RETRY: Duration = Duration::from_secs(5);
/// The stream's keep-alive comes every 15 s.
const READ_TIMEOUT: Duration = Duration::from_secs(45);

/// Whether a machine answers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reach {
    #[default]
    Connecting,
    Online,
    Away,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineTasks {
    pub machine: String,
    pub name: String,
    pub reach: Reach,
    /// When it was last read (RFC 3339).
    #[serde(default)]
    pub read_at: Option<String>,
    pub list: TaskList,
}

/// What the server keeps on disk of a machine's list.
#[derive(Default, Deserialize)]
struct Kept {
    name: String,
    list: TaskList,
}

#[derive(Deserialize)]
struct Lists {
    machines: Vec<MachineTasks>,
}

fn state() -> &'static Mutex<HashMap<String, MachineTasks>> {
    static STATE: OnceLock<Mutex<HashMap<String, MachineTasks>>> = OnceLock::new();
    STATE.get_or_init(Default::default)
}

/// Who is woken when the lists change, while its mark lives.
type Waiting = Vec<(Weak<AtomicBool>, UnboundedSender<()>)>;

fn waiting() -> &'static Mutex<Waiting> {
    static WAITING: OnceLock<Mutex<Waiting>> = OnceLock::new();
    WAITING.get_or_init(Default::default)
}

/// Wakes `wake` each time a machine says its tasks changed, while `alive`
/// is kept: an open conversation also shows its task's other ones (whether
/// one runs), which its own stream says nothing of.
pub(crate) fn wake_on_change(alive: Weak<AtomicBool>, wake: UnboundedSender<()>) {
    if let Ok(mut waiting) = waiting().lock() {
        waiting.push((alive, wake));
    }
}

fn say_changed() {
    if let Ok(mut waiting) = waiting().lock() {
        waiting.retain(|(alive, wake)| alive.strong_count() > 0 && wake.unbounded_send(()).is_ok());
    }
}

/// The machines' lists as last read; the followers start on the first call.
pub fn current() -> Vec<MachineTasks> {
    start();
    let mut all: Vec<MachineTasks> = state()
        .lock()
        .map(|state| state.values().cloned().collect())
        .unwrap_or_default();
    all.sort_by(|left, right| left.machine.cmp(&right.machine));
    all
}

/// Whether a machine answers, by id; none for one not paired.
pub fn reach(machine: &str) -> Option<Reach> {
    state().lock().ok()?.get(machine).map(|tasks| tasks.reach)
}

/// The tunnels and services a machine keeps up for its tasks, while it
/// answers.
pub fn always_on(machine: &str) -> Vec<dcc_infra::always_on::Shown> {
    state()
        .lock()
        .ok()
        .and_then(|state| {
            state
                .get(machine)
                .filter(|tasks| tasks.reach == Reach::Online)
                .map(|tasks| tasks.list.always_on.clone())
        })
        .unwrap_or_default()
}

/// The lists, as tests give them.
#[cfg(test)]
pub fn set_for_tests(lists: Vec<MachineTasks>) {
    if let Ok(mut state) = state().lock() {
        *state = lists
            .into_iter()
            .map(|tasks| (tasks.machine.clone(), tasks))
            .collect();
    }
}

fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    // Tests never reach this computer's running DCC.
    if cfg!(test) {
        return;
    }
    STARTED.get_or_init(|| {
        load_kept();
        thread::spawn(watch_server);
    });
}

/// The lists the server kept from the last run, shown at once (the server
/// here may still be starting), as connecting until it says otherwise.
fn load_kept() {
    let Some(dir) = kept_dir() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let Ok(mut state) = state().lock() else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let Some(machine) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let kept = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Kept>(&bytes).ok());
        if let Some(kept) = kept {
            state.insert(
                machine.to_string(),
                MachineTasks {
                    machine: machine.to_string(),
                    name: kept.name,
                    reach: Reach::Connecting,
                    read_at: std::fs::metadata(&path)
                        .and_then(|file| file.modified())
                        .ok()
                        .map(|at| chrono::DateTime::<chrono::Utc>::from(at).to_rfc3339()),
                    list: kept.list,
                },
            );
        }
    }
}

fn kept_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|home| home.join(".dcc").join("machine-lists"))
}

/// Reads the server's lists, then again on each of its announcements.
fn watch_server() {
    loop {
        let Some(api) = DesktopApi::load() else {
            thread::sleep(RETRY);
            continue;
        };
        if !read_all(&api) {
            thread::sleep(RETRY);
            continue;
        }
        listen(&api);
    }
}

/// Reads the server's lists into the state; false when it did not answer.
fn read_all(api: &DesktopApi) -> bool {
    let Some(lists) = api
        .get("/api/v1/machine-lists")
        .ok()
        .and_then(|value| serde_json::from_value::<Lists>(value).ok())
    else {
        return false;
    };
    let mut moved = false;
    if let Ok(mut state) = state().lock() {
        let reaches = |state: &HashMap<String, MachineTasks>| -> Vec<(String, Reach)> {
            let mut all: Vec<(String, Reach)> = state
                .values()
                .map(|tasks| (tasks.machine.clone(), tasks.reach))
                .collect();
            all.sort_by(|left, right| left.0.cmp(&right.0));
            all
        };
        let before = reaches(&state);
        *state = lists
            .machines
            .into_iter()
            .map(|tasks| (tasks.machine.clone(), tasks))
            .collect();
        moved = reaches(&state) != before;
    }
    if moved {
        super::machine_places::reach_changed();
    }
    true
}

/// Reads again on each `event: machine-lists`, and every 30 s; returns
/// when the stream ends.
fn listen(api: &DesktopApi) {
    let Ok((reader, chunked)) = api.open_stream(LIFECYCLE_STREAM, READ_TIMEOUT) else {
        thread::sleep(EVERY);
        return;
    };
    let mut body = Body::new(reader, chunked);
    let mut frames = SseFrames::default();
    let mut buffer = [0u8; 16 * 1024];
    let mut read_at = Instant::now();
    loop {
        let mut changed = false;
        while let Some((event, _)) = frames.next_frame() {
            changed |= event == "machine-lists";
        }
        if changed || read_at.elapsed() >= EVERY {
            if !read_all(api) {
                return;
            }
            if changed {
                say_changed();
            }
            read_at = Instant::now();
        }
        match body.read(&mut buffer) {
            Ok(0) | Err(_) => return,
            Ok(read) => frames.feed(&buffer[..read]),
        }
    }
}

/// Reads a machine's list now (after a change made to one of its tasks
/// from here). Blocking: run off the UI thread.
pub fn read_now(machine: &str) {
    if cfg!(test) {
        return;
    }
    let Some(api) = DesktopApi::load() else {
        return;
    };
    let _ = api.post(
        &format!("/api/v1/machine-lists/{machine}/read"),
        &serde_json::json!({}),
    );
    read_all(&api);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn a_change_wakes_only_who_still_follows() {
        let (kept, mut woken) = futures::channel::mpsc::unbounded();
        let (gone, mut quiet) = futures::channel::mpsc::unbounded();
        let (here, left) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        wake_on_change(Arc::downgrade(&here), kept);
        wake_on_change(Arc::downgrade(&left), gone);
        drop(left);
        say_changed();
        assert!(woken.try_recv().is_ok());
        assert!(quiet.try_recv().is_err());
    }
}
