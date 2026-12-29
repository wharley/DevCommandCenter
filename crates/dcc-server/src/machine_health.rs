//! This machine's health for the app that reaches it (`/api/v1/machine/health`):
//! processor, memory and the home's disk, how hard each is pressed (T3's
//! levels, with its hysteresis so a level does not blink), and "Rodando
//! agora": the memory each task's processes use, grouped by the folder they
//! run in, with the heaviest command, and how much is DCC's altogether.
//! "Parar" ends a task's processes, not the agents DCC runs (those stop with
//! the turn).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use sysinfo::{Disks, Pid, ProcessRefreshKind, System, UpdateKind};

use crate::machine_memory::{footprint, started_by_dcc, swapped_out, Kin};

const GIB: u64 = 1024 * 1024 * 1024;
/// A level holds until its value falls below this share of the threshold.
const EXIT_RATIO: f64 = 0.4;
/// A task shows in "Rodando agora" from this much memory.
const SHOWN_FROM: u64 = 64 * 1024 * 1024;
const MOST_TASKS: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    #[default]
    None,
    Elevated,
    Severe,
}

fn rank(level: Level) -> u8 {
    match level {
        Level::None => 0,
        Level::Elevated => 1,
        Level::Severe => 2,
    }
}

/// `value` against thresholds; a level already reached holds down to
/// `EXIT_RATIO` of its threshold.
pub fn grade(previous: Level, value: Option<f64>, elevated: f64, severe: f64) -> Level {
    let Some(value) = value else {
        return Level::None;
    };
    let holds = |level: Level, threshold: f64| {
        value
            >= if rank(previous) >= rank(level) {
                threshold * EXIT_RATIO
            } else {
                threshold
            }
    };
    if holds(Level::Severe, severe) {
        Level::Severe
    } else if holds(Level::Elevated, elevated) {
        Level::Elevated
    } else {
        Level::None
    }
}

fn worst(levels: &[Level]) -> Level {
    levels
        .iter()
        .copied()
        .max_by_key(|level| rank(*level))
        .unwrap_or_default()
}

/// What the memory level is read from.
#[derive(Clone, Copy, Debug, Default)]
pub struct MemorySample {
    /// Linux PSI, `some` and `full` over 10 s, in percent.
    pub some: Option<f64>,
    pub full: Option<f64>,
    /// macOS `kern.memorystatus_vm_pressure_level` (1 normal, 2 warn, 4 critical).
    pub darwin: Option<u32>,
    /// Available memory over total.
    pub available_share: Option<f64>,
}

/// T3's memory level: PSI where Linux has it, the kernel's own level on a
/// Mac, and short memory (under 10 % / 5 % free) where neither answers.
pub fn memory_level(previous: Level, sample: MemorySample) -> Level {
    let psi = worst(&[
        grade(previous, sample.some, 10.0, f64::INFINITY),
        grade(previous, sample.full, 2.0, 10.0),
    ]);
    let darwin = match sample.darwin {
        Some(level) if level >= 4 => Level::Severe,
        Some(level) if level >= 2 => Level::Elevated,
        _ => Level::None,
    };
    let short = if sample.some.is_none() && sample.darwin.is_none() {
        grade(
            previous,
            sample.available_share.map(|share| 1.0 - share),
            0.90,
            0.95,
        )
    } else {
        Level::None
    };
    worst(&[psi, darwin, short])
}

/// T3's disk level: under 20 GB (or 15 %) free is elevated, under 5 GB (or
/// 5 %) severe; a level holds until a quarter more is free.
pub fn disk_level(previous: Level, free: u64, total: u64) -> Level {
    let below = |level: Level, limit: f64| {
        let limit = if rank(previous) >= rank(level) {
            limit * 1.25
        } else {
            limit
        };
        (free as f64) < limit
    };
    if below(Level::Severe, (5 * GIB).min(total / 20) as f64) {
        Level::Severe
    } else if below(Level::Elevated, (20 * GIB).min(total / 100 * 15) as f64) {
        Level::Elevated
    } else {
        Level::None
    }
}

/// A task whose processes are measured.
#[derive(Clone, Debug)]
pub struct TaskFolder {
    pub workspace_id: String,
    pub session_id: Option<String>,
    pub title: String,
    pub project: String,
    pub path: PathBuf,
    pub running: bool,
}

/// A process as the grouping reads it.
#[derive(Clone, Debug)]
pub struct Measured {
    pub pid: u32,
    pub parent: Option<u32>,
    /// An agent DCC runs: it counts in its running task, but "Parar" ends it
    /// through the turn.
    pub agent: bool,
    pub cwd: Option<PathBuf>,
    pub memory: u64,
    pub command: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskUse {
    pub workspace_id: String,
    pub session_id: Option<String>,
    pub title: String,
    pub project: String,
    pub running: bool,
    pub memory_bytes: u64,
    /// The command eating the most ("cargo test").
    pub heaviest: String,
    #[serde(skip)]
    pub pids: Vec<u32>,
}

/// Which task a folder belongs to: the deepest task folder holding it; a
/// folder two tasks share (the project's checkout) goes to the first, the
/// running one or the latest.
fn owner<'a>(tasks: &'a [TaskFolder], cwd: &Path) -> Option<&'a TaskFolder> {
    tasks
        .iter()
        .filter(|task| !task.path.as_os_str().is_empty() && cwd.starts_with(&task.path))
        .max_by_key(|task| task.path.components().count())
        .and_then(|deepest| tasks.iter().find(|task| task.path == deepest.path))
}

/// The tasks' memory, heaviest first, those under `SHOWN_FROM` left out.
pub fn group(tasks: &[TaskFolder], processes: &[Measured]) -> Vec<TaskUse> {
    let mut uses: HashMap<&str, (TaskUse, u64)> = HashMap::new();
    for process in processes {
        let Some(task) = process.cwd.as_deref().and_then(|cwd| owner(tasks, cwd)) else {
            continue;
        };
        if process.agent && !task.running {
            continue;
        }
        let (entry, heaviest) = uses.entry(&task.workspace_id).or_insert_with(|| {
            (
                TaskUse {
                    workspace_id: task.workspace_id.clone(),
                    session_id: task.session_id.clone(),
                    title: task.title.clone(),
                    project: task.project.clone(),
                    running: task.running,
                    memory_bytes: 0,
                    heaviest: String::new(),
                    pids: Vec::new(),
                },
                0,
            )
        });
        entry.memory_bytes += process.memory;
        if !process.agent {
            entry.pids.push(process.pid);
        }
        if process.memory > *heaviest {
            *heaviest = process.memory;
            entry.heaviest = process.command.clone();
        }
    }
    let mut uses: Vec<TaskUse> = uses
        .into_values()
        .map(|(task, _)| task)
        .filter(|task| task.memory_bytes >= SHOWN_FROM)
        .collect();
    uses.sort_by(|a, b| b.memory_bytes.cmp(&a.memory_bytes));
    uses.truncate(MOST_TASKS);
    uses
}

/// "cargo test" from `/home/dcc/.cargo/bin/cargo test --lib`: the program's
/// name and its first word that is not a flag.
pub fn command_label(name: &str, cmd: &[String]) -> String {
    let program = cmd
        .first()
        .and_then(|first| Path::new(first).file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| name.to_string());
    match cmd
        .iter()
        .skip(1)
        .find(|word| !word.starts_with('-') && !word.contains('/'))
    {
        Some(word) if word.len() <= 24 => format!("{program} {word}"),
        _ => program,
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub cpu_percent: Option<f64>,
    pub cores: usize,
    pub memory_used: u64,
    pub memory_total: u64,
    pub disk_free: u64,
    pub disk_total: u64,
    pub memory_level: Level,
    pub disk_level: Level,
    pub uptime_secs: u64,
    /// What DCC, its agents and all they started hold.
    pub dcc_bytes: u64,
    /// Bytes a Mac wrote to swap since it started.
    pub swapped_out: Option<u64>,
    pub tasks: Vec<TaskUse>,
}

pub struct Sampler {
    system: System,
    disks: Disks,
    memory: Level,
    disk: Level,
    last_cpu: Option<Instant>,
}

impl Default for Sampler {
    fn default() -> Self {
        Self {
            system: System::new(),
            disks: Disks::new(),
            memory: Level::None,
            disk: Level::None,
            last_cpu: None,
        }
    }
}

/// The database, to know the tasks, and what DCC itself runs, to leave out.
pub struct MachineHealth {
    pub db_path: PathBuf,
    pub daemon_pid: Arc<Mutex<Option<u32>>>,
    pub sampler: Mutex<Sampler>,
}

impl MachineHealth {
    pub fn read(&self) -> Result<Health, String> {
        let tasks = read_task_folders(&self.db_path).unwrap_or_default();
        let mut sampler = self.sampler.lock().map_err(|_| "busy".to_string())?;
        Ok(sampler.sample(&tasks, self.own_pids()))
    }

    /// Ends `workspace_id`'s processes, except DCC's own and the agents it
    /// started (their turn stops through the session); answers how many.
    pub fn stop(&self, workspace_id: &str) -> Result<usize, String> {
        let tasks = read_task_folders(&self.db_path)?;
        let mut sampler = self.sampler.lock().map_err(|_| "busy".to_string())?;
        let own = self.own_pids();
        let health = sampler.sample(&tasks, own.clone());
        let Some(task) = health
            .tasks
            .iter()
            .find(|task| task.workspace_id == workspace_id)
        else {
            return Ok(0);
        };
        let mut stopped = 0;
        for pid in &task.pids {
            if let Some(process) = sampler.system.process(Pid::from_u32(*pid)) {
                if process.kill_with(sysinfo::Signal::Term).unwrap_or(false) {
                    stopped += 1;
                }
            }
        }
        Ok(stopped)
    }

    fn own_pids(&self) -> Vec<u32> {
        let mut own = vec![std::process::id()];
        own.extend(self.daemon_pid.lock().ok().and_then(|pid| *pid));
        own
    }
}

impl Sampler {
    fn sample(&mut self, tasks: &[TaskFolder], own: Vec<u32>) -> Health {
        self.system.refresh_memory();
        self.system.refresh_cpu_usage();
        let warm = self
            .last_cpu
            .is_some_and(|last| last.elapsed() < Duration::from_secs(60));
        self.last_cpu = Some(Instant::now());
        self.system.refresh_processes_specifics(
            ProcessRefreshKind::new()
                .with_memory()
                .with_cwd(UpdateKind::Always)
                .with_cmd(UpdateKind::OnlyIfNotSet),
        );
        self.disks.refresh_list();

        let total = self.system.total_memory();
        let available = self.system.available_memory();
        let (some, full) = linux_psi();
        self.memory = memory_level(
            self.memory,
            MemorySample {
                some,
                full,
                darwin: darwin_pressure(),
                available_share: (total > 0).then(|| available as f64 / total as f64),
            },
        );
        let (disk_free, disk_total) = home_disk(&self.disks);
        self.disk = disk_level(self.disk, disk_free, disk_total);

        let processes = measured(&self.system, &own);
        let dcc_bytes = dcc_memory(tasks, &own, &processes);

        Health {
            cpu_percent: warm.then(|| f64::from(self.system.global_cpu_info().cpu_usage())),
            cores: self.system.cpus().len().max(1),
            memory_used: total.saturating_sub(available),
            memory_total: total,
            disk_free,
            disk_total,
            memory_level: self.memory,
            disk_level: self.disk,
            uptime_secs: System::uptime(),
            dcc_bytes,
            swapped_out: swapped_out(),
            tasks: group(
                tasks,
                &processes
                    .into_iter()
                    .filter(|process| !own.contains(&process.pid))
                    .collect::<Vec<_>>(),
            ),
        }
    }
}

/// Every process, DCC's direct children marked as its agents. Threads are
/// left out: Linux lists each one with its process's whole memory, and a
/// signal to one reaches the process.
fn measured(system: &System, own: &[u32]) -> Vec<Measured> {
    system
        .processes()
        .iter()
        .filter(|(_, process)| process.thread_kind().is_none())
        .map(|(pid, process)| {
            let parent = process.parent().map(Pid::as_u32);
            Measured {
                pid: pid.as_u32(),
                parent,
                agent: parent.is_some_and(|parent| own.contains(&parent)),
                cwd: process.cwd().map(Path::to_path_buf),
                memory: footprint(pid.as_u32()).unwrap_or_else(|| process.memory()),
                command: command_label(process.name(), process.cmd()),
            }
        })
        .collect()
}

/// What DCC and everything it started hold.
fn dcc_memory(tasks: &[TaskFolder], own: &[u32], processes: &[Measured]) -> u64 {
    let kin: Vec<Kin> = processes
        .iter()
        .map(|process| Kin {
            pid: process.pid,
            parent: process.parent,
            in_task: process
                .cwd
                .as_deref()
                .is_some_and(|cwd| owner(tasks, cwd).is_some()),
        })
        .collect();
    let ours = started_by_dcc(own, &kin);
    processes
        .iter()
        .filter(|process| ours.contains(&process.pid))
        .map(|process| process.memory)
        .sum()
}

/// The disk holding the home: the deepest mount point above it.
fn home_disk(disks: &Disks) -> (u64, u64) {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    disks
        .list()
        .iter()
        .filter(|disk| home.starts_with(disk.mount_point()))
        .max_by_key(|disk| disk.mount_point().components().count())
        .map(|disk| (disk.available_space(), disk.total_space()))
        .unwrap_or((0, 0))
}

/// `some`/`full` avg10 from `/proc/pressure/memory`.
fn linux_psi() -> (Option<f64>, Option<f64>) {
    let Ok(text) = std::fs::read_to_string("/proc/pressure/memory") else {
        return (None, None);
    };
    (psi_avg10(&text, "some"), psi_avg10(&text, "full"))
}

pub fn psi_avg10(text: &str, kind: &str) -> Option<f64> {
    text.lines()
        .find(|line| line.starts_with(kind))?
        .split_whitespace()
        .find_map(|field| field.strip_prefix("avg10="))?
        .parse()
        .ok()
}

#[cfg(target_os = "macos")]
fn darwin_pressure() -> Option<u32> {
    let mut level: libc::c_int = 0;
    let mut size = std::mem::size_of::<libc::c_int>();
    // SAFETY: a read-only sysctl into a buffer of its own size.
    let status = unsafe {
        libc::sysctlbyname(
            c"kern.memorystatus_vm_pressure_level".as_ptr(),
            (&mut level as *mut libc::c_int).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (status == 0).then_some(level as u32)
}

#[cfg(not(target_os = "macos"))]
fn darwin_pressure() -> Option<u32> {
    None
}

/// The tasks not archived, with the folder they run in.
fn read_task_folders(db_path: &Path) -> Result<Vec<TaskFolder>, String> {
    let mut conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| error.to_string())?;
    conn.busy_timeout(Duration::from_millis(300))
        .map_err(|error| error.to_string())?;
    task_folders(&mut conn).map_err(|error| error.to_string())
}

pub(crate) fn task_folders(conn: &mut Connection) -> Result<Vec<TaskFolder>, rusqlite::Error> {
    // This computer's own: a machine's tasks run on the machine.
    let running: HashMap<String, String> = crate::menu_bar_snapshot::read_local_work(conn)?
        .into_iter()
        .map(|task| (task.workspace_id, task.session_id))
        .collect();
    let mut statement = conn.prepare(
        "SELECT w.id, COALESCE(NULLIF(w.name,''), t.title, ''), s.id,
                COALESCE(r.display_name, r.name, ''),
                COALESCE(NULLIF(w.worktree_path,''), w.root_path)
         FROM dcc_workspaces w
         LEFT JOIN dcc_sessions s ON s.workspace_id = w.id
         LEFT JOIN dcc_threads t ON t.session_id = s.id
         LEFT JOIN dcc_repositories r ON r.project_id = w.project_id
         WHERE w.state NOT IN ('archived','completed')
         ORDER BY w.updated_at DESC",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
        ))
    })?;
    let mut seen = std::collections::HashSet::new();
    let mut folders = Vec::new();
    for row in rows {
        let (workspace_id, title, session_id, project, path) = row?;
        if !seen.insert(workspace_id.clone()) {
            continue;
        }
        folders.push(TaskFolder {
            running: running.contains_key(&workspace_id),
            session_id: running.get(&workspace_id).cloned().or(session_id),
            workspace_id,
            title,
            project,
            path: PathBuf::from(path),
        });
    }
    // A running task wins a folder it shares (the project's checkout).
    folders.sort_by_key(|folder| !folder.running);
    Ok(folders)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: &str, path: &str, running: bool) -> TaskFolder {
        TaskFolder {
            workspace_id: id.into(),
            session_id: None,
            title: id.into(),
            project: "p".into(),
            path: path.into(),
            running,
        }
    }

    fn process(pid: u32, cwd: &str, mib: u64, command: &str) -> Measured {
        Measured {
            pid,
            parent: None,
            agent: false,
            cwd: Some(cwd.into()),
            memory: mib * 1024 * 1024,
            command: command.into(),
        }
    }

    #[test]
    fn a_level_holds_until_it_clearly_passes() {
        assert_eq!(grade(Level::None, Some(5.0), 10.0, 50.0), Level::None);
        assert_eq!(grade(Level::None, Some(12.0), 10.0, 50.0), Level::Elevated);
        // Reached, it holds down to 40 % of the threshold.
        assert_eq!(
            grade(Level::Elevated, Some(5.0), 10.0, 50.0),
            Level::Elevated
        );
        assert_eq!(grade(Level::Elevated, Some(3.0), 10.0, 50.0), Level::None);
        assert_eq!(grade(Level::None, None, 10.0, 50.0), Level::None);
    }

    #[test]
    fn memory_reads_psi_the_mac_or_what_is_free() {
        let psi = MemorySample {
            some: Some(1.0),
            full: Some(11.0),
            ..Default::default()
        };
        assert_eq!(memory_level(Level::None, psi), Level::Severe);
        let mac = MemorySample {
            darwin: Some(2),
            available_share: Some(0.5),
            ..Default::default()
        };
        assert_eq!(memory_level(Level::None, mac), Level::Elevated);
        let bare = MemorySample {
            available_share: Some(0.04),
            ..Default::default()
        };
        assert_eq!(memory_level(Level::None, bare), Level::Severe);
        // PSI calm: a full page cache is not pressure.
        let calm = MemorySample {
            some: Some(0.0),
            full: Some(0.0),
            available_share: Some(0.02),
            ..Default::default()
        };
        assert_eq!(memory_level(Level::None, calm), Level::None);
    }

    #[test]
    fn a_disk_warns_under_20_gb_and_15_percent() {
        let total = 193 * GIB;
        assert_eq!(disk_level(Level::None, 171 * GIB, total), Level::None);
        assert_eq!(disk_level(Level::None, 15 * GIB, total), Level::Elevated);
        assert_eq!(disk_level(Level::None, 4 * GIB, total), Level::Severe);
        assert_eq!(
            disk_level(Level::Elevated, 22 * GIB, total),
            Level::Elevated
        );
    }

    #[test]
    fn processes_go_to_the_task_whose_folder_holds_them() {
        let tasks = [
            task("sms", "/home/dcc/w/sms", true),
            task("relay", "/home/dcc/w/relay", true),
            task("checkout", "/home/dcc/p/app", false),
        ];
        let processes = [
            process(1, "/home/dcc/w/sms/apps/web", 2000, "yarn test"),
            process(2, "/home/dcc/w/sms", 400, "node"),
            process(3, "/home/dcc/w/relay/crates/x", 3100, "cargo test"),
            process(4, "/home/dcc/p/app", 10, "sh"),
            process(5, "/tmp", 9000, "elsewhere"),
        ];
        let uses = group(&tasks, &processes);
        let shown: Vec<(&str, u64, &str)> = uses
            .iter()
            .map(|u| {
                (
                    u.workspace_id.as_str(),
                    u.memory_bytes / 1024 / 1024,
                    u.heaviest.as_str(),
                )
            })
            .collect();
        // Heaviest first; a task under 64 MB and a stray process are left out.
        assert_eq!(
            shown,
            [("relay", 3100, "cargo test"), ("sms", 2400, "yarn test")]
        );
        assert_eq!(uses[1].pids.len(), 2);
    }

    #[test]
    fn an_agent_counts_in_its_running_task_but_is_not_stopped_there() {
        let agent = |pid, cwd| Measured {
            agent: true,
            ..process(pid, cwd, 900, "codex app-server")
        };
        let tasks = [task("on", "/w/on", true), task("off", "/w/off", false)];
        let uses = group(
            &tasks,
            &[
                agent(1, "/w/on"),
                process(2, "/w/on", 100, "yarn test"),
                agent(3, "/w/off"),
            ],
        );
        assert_eq!(uses.len(), 1);
        assert_eq!(uses[0].memory_bytes, 1000 * 1024 * 1024);
        assert_eq!(uses[0].pids, [2]);
    }

    /// Only Linux lists them.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_process_counts_once_whatever_its_threads() {
        let (stop, wait) = std::sync::mpsc::channel::<()>();
        let thread = std::thread::spawn(move || wait.recv());
        let mut system = System::new();
        system.refresh_processes_specifics(ProcessRefreshKind::new().with_memory());
        let me = std::process::id();
        let threads: Vec<u32> = std::fs::read_dir("/proc/self/task")
            .unwrap()
            .map(|entry| {
                entry
                    .unwrap()
                    .file_name()
                    .to_str()
                    .unwrap()
                    .parse()
                    .unwrap()
            })
            .filter(|id| *id != me)
            .collect();
        assert!(threads
            .iter()
            .any(|id| system.process(Pid::from_u32(*id)).is_some()));

        let pids: Vec<u32> = measured(&system, &[]).iter().map(|p| p.pid).collect();
        assert!(pids.contains(&me));
        assert!(!pids.iter().any(|pid| threads.contains(pid)));
        drop(stop);
        let _ = thread.join();
    }

    #[test]
    fn a_shared_checkout_goes_to_the_running_task() {
        // `task_folders` puts the running ones first.
        let tasks = [
            task("running", "/p/app", true),
            task("idle", "/p/app", false),
        ];
        let uses = group(&tasks, &[process(1, "/p/app/src", 500, "cargo build")]);
        assert_eq!(uses[0].workspace_id, "running");
    }

    #[test]
    fn a_command_reads_as_program_and_verb() {
        let cmd = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        assert_eq!(
            command_label(
                "cargo",
                &cmd(&["/home/dcc/.cargo/bin/cargo", "test", "--lib"])
            ),
            "cargo test"
        );
        assert_eq!(
            command_label("node", &cmd(&["node", "/x/y.js", "--watch"])),
            "node"
        );
        assert_eq!(command_label("rustc", &[]), "rustc");
    }

    #[test]
    fn psi_reads_the_ten_second_average() {
        let text = "some avg10=1.50 avg60=0.10 avg300=0.00 total=1\nfull avg10=0.25 avg60=0.00 avg300=0.00 total=1\n";
        assert_eq!(psi_avg10(text, "some"), Some(1.5));
        assert_eq!(psi_avg10(text, "full"), Some(0.25));
    }
}
