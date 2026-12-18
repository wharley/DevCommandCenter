//! Each paired machine's tasks as it last listed them, and whether it is
//! answering: the task list joins them to this Mac's own
//! (`docs/PLANO_TAREFAS_NA_MAQUINA.md`, F3). One follower per machine reads
//! its list again on each event of its `lifecycle` stream, and every 30 s
//! while the stream is quiet (Superset's `useHostWorkspaces` polls 30 s).
//! The last list is kept on disk, so a machine that does not answer still
//! shows its tasks, marked as away (T3's offline rows).

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use dcc_server::task_list::TaskList;
use serde::{Deserialize, Serialize};

use super::desktop_api::{DesktopApi, LIFECYCLE_STREAM};
use super::sse::{Body, SseFrames};

/// Read again at least this often.
const EVERY: Duration = Duration::from_secs(30);
/// A machine that did not answer is tried again after this.
const RETRY: Duration = Duration::from_secs(5);
/// The paired machines are read again this often.
const MACHINES_EVERY: Duration = Duration::from_secs(30);
/// The stream's keep-alive comes every 15 s.
const READ_TIMEOUT: Duration = Duration::from_secs(45);

/// Whether a machine answers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reach {
    #[default]
    Connecting,
    Online,
    Away,
}

#[derive(Clone, Debug, Default)]
pub struct MachineTasks {
    pub machine: String,
    pub name: String,
    pub reach: Reach,
    pub list: TaskList,
}

/// What is kept on disk of a machine's list.
#[derive(Default, Serialize, Deserialize)]
struct Kept {
    name: String,
    list: TaskList,
}

fn state() -> &'static Mutex<HashMap<String, MachineTasks>> {
    static STATE: OnceLock<Mutex<HashMap<String, MachineTasks>>> = OnceLock::new();
    STATE.get_or_init(Default::default)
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
        thread::spawn(watch_machines);
    });
}

/// The lists kept from the last run, shown at once (the server here may
/// still be starting), as connecting until their machines answer.
fn load_kept() {
    let Some(dir) = kept_path("x").and_then(|path| path.parent().map(PathBuf::from)) else {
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
        if let Some(kept) = read_kept(machine) {
            state.insert(
                machine.to_string(),
                MachineTasks {
                    machine: machine.to_string(),
                    name: kept.name,
                    reach: Reach::Connecting,
                    list: kept.list,
                },
            );
        }
    }
}

/// Follows every paired machine; forgets one that is no longer paired.
fn watch_machines() {
    let mut following: HashSet<String> = HashSet::new();
    loop {
        let machines = DesktopApi::load().and_then(|api| api.machines().ok());
        // The server here is still starting: soon again.
        let Some(machines) = machines else {
            thread::sleep(RETRY);
            continue;
        };
        let paired: HashSet<String> = machines.iter().map(|m| m.id.clone()).collect();
        let known: Vec<String> = state()
            .lock()
            .map(|state| state.keys().cloned().collect())
            .unwrap_or_default();
        // Unpaired since: its tasks and its kept list go.
        for gone in known.iter().filter(|id| !paired.contains(*id)) {
            following.remove(gone);
            forget(gone);
        }
        for machine in machines {
            if following.insert(machine.id.clone()) {
                let (id, name) = (machine.id, machine.name);
                thread::spawn(move || follow(id, name));
            }
        }
        thread::sleep(MACHINES_EVERY);
    }
}

fn paired(machine: &str) -> bool {
    state()
        .lock()
        .is_ok_and(|state| state.contains_key(machine))
}

fn forget(machine: &str) {
    if let Ok(mut state) = state().lock() {
        state.remove(machine);
    }
    if let Some(path) = kept_path(machine) {
        let _ = std::fs::remove_file(path);
    }
}

fn set(machine: &str, change: impl FnOnce(&mut MachineTasks)) {
    let mut moved = false;
    if let Ok(mut state) = state().lock()
        && let Some(tasks) = state.get_mut(machine)
    {
        let before = tasks.reach;
        change(tasks);
        moved = tasks.reach != before;
    }
    if moved {
        super::machine_places::reach_changed();
    }
}

/// One machine: its kept list first, then its own answers while paired.
fn follow(machine: String, name: String) {
    if let Ok(mut state) = state().lock()
        && !state.contains_key(&machine)
    {
        let kept = read_kept(&machine).unwrap_or_default();
        state.insert(
            machine.clone(),
            MachineTasks {
                machine: machine.clone(),
                name: if name.is_empty() { kept.name } else { name },
                reach: Reach::Connecting,
                list: kept.list,
            },
        );
    }
    while paired(&machine) {
        set(&machine, |tasks| {
            if tasks.reach == Reach::Away {
                tasks.reach = Reach::Connecting;
            }
        });
        let Some(api) = DesktopApi::load().map(|api| api.on_machine(&machine)) else {
            thread::sleep(RETRY);
            continue;
        };
        if !read_list(&machine, &api) {
            set(&machine, |tasks| tasks.reach = Reach::Away);
            thread::sleep(RETRY);
            continue;
        }
        listen(&machine, &api);
    }
}

/// Reads a machine's list now (after a change made to one of its tasks
/// from here). Blocking: run off the UI thread.
pub fn read_now(machine: &str) {
    if cfg!(test) || !paired(machine) {
        return;
    }
    if let Some(api) = DesktopApi::load().map(|api| api.on_machine(machine)) {
        read_list(machine, &api);
    }
}

/// Reads the machine's list into the state and onto disk; false when the
/// machine did not answer.
fn read_list(machine: &str, api: &DesktopApi) -> bool {
    let Some(list) = api
        .get("/api/v1/task-list")
        .ok()
        .and_then(|value| serde_json::from_value::<TaskList>(value).ok())
    else {
        return false;
    };
    let mut name = String::new();
    set(machine, |tasks| {
        tasks.reach = Reach::Online;
        tasks.list = list.clone();
        name = tasks.name.clone();
    });
    write_kept(machine, &Kept { name, list });
    true
}

/// Reads the list again on each lifecycle event, and every 30 s; returns
/// when the stream ends (the machine left).
fn listen(machine: &str, api: &DesktopApi) {
    let Ok((reader, chunked)) = api.open_stream(LIFECYCLE_STREAM, READ_TIMEOUT) else {
        // No stream: read again in a while all the same.
        thread::sleep(EVERY);
        return;
    };
    let mut body = Body::new(reader, chunked);
    let mut frames = SseFrames::default();
    let mut buffer = [0u8; 16 * 1024];
    let mut read_at = Instant::now();
    loop {
        let mut changed = false;
        while frames.next_frame().is_some() {
            changed = true;
        }
        if !paired(machine) {
            return;
        }
        if changed || read_at.elapsed() >= EVERY {
            if !read_list(machine, api) {
                set(machine, |tasks| tasks.reach = Reach::Away);
                return;
            }
            read_at = Instant::now();
        }
        match body.read(&mut buffer) {
            Ok(0) | Err(_) => {
                set(machine, |tasks| tasks.reach = Reach::Away);
                return;
            }
            Ok(read) => frames.feed(&buffer[..read]),
        }
    }
}

fn kept_path(machine: &str) -> Option<PathBuf> {
    let safe: String = machine
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    (!safe.is_empty())
        .then(dirs::home_dir)
        .flatten()
        .map(|home| {
            home.join(".dcc")
                .join("machine-lists")
                .join(format!("{safe}.json"))
        })
}

fn read_kept(machine: &str) -> Option<Kept> {
    serde_json::from_slice(&std::fs::read(kept_path(machine)?).ok()?).ok()
}

fn write_kept(machine: &str, kept: &Kept) {
    let Some(path) = kept_path(machine) else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(bytes) = serde_json::to_vec(kept) {
        let partial = path.with_extension("json.partial");
        if std::fs::write(&partial, bytes).is_ok() {
            let _ = std::fs::rename(partial, path);
        }
    }
}
