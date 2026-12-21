//! "Sempre ligados" (`docs/mockups/sempre-ligados-na-maquina.html`, local):
//! the tunnels and services a machine keeps up for its tasks. The person
//! pastes the command they would run in a terminal; this server runs it,
//! says it is up only while its port answers, turns it on again when it
//! falls, and brings back at its own start what was on. Only `dcc serve` on
//! a machine keeps any (`start`): on the person's computer there is none.

mod aws;
mod door;
mod probe;
mod run;
mod store;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use dcc_infra::always_on::aws_profile::{profiles, Access};
use dcc_infra::always_on::{command, set_shown, Health, Shown};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio::task::JoinHandle;

pub use aws::search_path;
use store::{AccessKept, Item, Store};

/// Lines kept of what an item printed.
const LINES: usize = 400;
const LINE: usize = 600;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum State {
    /// Turned off by the person.
    Off,
    /// The AWS programs are being installed.
    Installing,
    Starting,
    Up {
        /// Unix seconds.
        since: i64,
    },
    Retrying {
        attempt: u32,
        /// It was up and fell; otherwise it never answered yet.
        fell: bool,
    },
    /// The AWS sign-in on this machine expired, or was never done.
    SignIn {
        first: bool,
    },
    /// The AWS key is missing or was refused.
    Key {
        message: String,
    },
    /// Another program has its port.
    PortBusy,
    Failed {
        message: String,
    },
}

impl State {
    fn health(&self) -> Option<Health> {
        Some(match self {
            State::Off => return None,
            State::Up { .. } => Health::Up,
            State::Installing | State::Starting | State::Retrying { .. } => Health::Coming,
            State::SignIn { .. } | State::Key { .. } | State::PortBusy | State::Failed { .. } => {
                Health::NeedsPerson
            }
        })
    }
}

/// An item as the desktop shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub command: String,
    pub port: u16,
    /// The AWS access kept for it, as the person knows it.
    pub access: Option<String>,
    #[serde(flatten)]
    pub state: State,
}

/// What the desktop asks to keep: a new item, or one changed.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wanted {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub command: String,
    pub port: u16,
    /// A new AWS access; none leaves the one kept.
    #[serde(default)]
    pub access: Option<Access>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    #[serde(default)]
    pub id: Option<String>,
    pub command: String,
    #[serde(default)]
    pub port: Option<u16>,
}

/// "O que esse comando precisa", as this machine is now.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Checked {
    /// Who has the port, when it is not free: another item's name, or ""
    /// for a program that is not DCC's.
    pub port_taken: Option<String>,
    /// The program it runs and this machine lacks.
    pub missing: Option<String>,
    pub aws: Option<AwsChecked>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AwsChecked {
    pub installed: bool,
    /// The access it would use, when there is one.
    pub access: Option<String>,
}

struct Running {
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

struct Entry {
    item: Item,
    state: State,
    output: VecDeque<String>,
    /// Where in `output` its last run starts.
    run_from: usize,
}

pub struct Keeper {
    store: Store,
    /// Where the ports open to Claude's sandbox (`door`).
    doors: PathBuf,
    pace: run::Pace,
    entries: Mutex<Vec<Entry>>,
    /// The ones being kept, by id. Held while one starts or stops, so two
    /// clicks never run the same command twice.
    running: tokio::sync::Mutex<HashMap<String, Running>>,
    installing: tokio::sync::Mutex<()>,
    /// Whether changes reach the tasks (`set_shown`): not in tests.
    tells: bool,
}

/// `program`, on the path the commands run with (or as a path).
fn has_program(program: &str) -> bool {
    if program.contains('/') {
        let path = match program.strip_prefix("~/") {
            Some(rest) => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(rest),
            None => PathBuf::from(program),
        };
        return path.is_file();
    }
    // The shell's own words are programs too (`cd x && …`).
    const SHELL: [&str; 8] = ["cd", "source", ".", "while", "for", "if", "until", "set"];
    SHELL.contains(&program)
        || search_path()
            .split(':')
            .any(|dir| Path::new(dir).join(program).is_file())
}

fn clip(line: &str) -> String {
    let line = crate::machine_sign_in::plain(line);
    let line = line.trim_end();
    match line.char_indices().nth(LINE) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line.to_string(),
    }
}

impl Keeper {
    fn new(dir: PathBuf, pace: run::Pace, tells: bool) -> Arc<Self> {
        let doors = dir.with_file_name("always-on-doors");
        if let Err(error) = door::prepare(&doors) {
            eprintln!("[DCC][always-on] {}: {error}", doors.display());
        }
        let store = Store::new(dir);
        let entries = store
            .list()
            .into_iter()
            .map(|item| Entry {
                state: if item.on { State::Starting } else { State::Off },
                item,
                output: VecDeque::new(),
                run_from: 0,
            })
            .collect();
        Arc::new(Self {
            store,
            doors,
            pace,
            entries: Mutex::new(entries),
            running: Default::default(),
            installing: Default::default(),
            tells,
        })
    }

    fn entries(&self) -> MutexGuard<'_, Vec<Entry>> {
        self.entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn with<T>(&self, id: &str, change: impl FnOnce(&mut Entry) -> T) -> Option<T> {
        self.entries()
            .iter_mut()
            .find(|entry| entry.item.id == id)
            .map(change)
    }

    /// Tells the tasks and their agents what is on.
    fn tell(&self) {
        if !self.tells {
            return;
        }
        let shown = self
            .entries()
            .iter()
            .filter_map(|entry| {
                Some(Shown {
                    name: entry.item.name.clone(),
                    port: entry.item.port,
                    health: entry.state.health()?,
                })
            })
            .collect();
        set_shown(shown);
    }

    fn set(&self, id: &str, state: State) {
        self.with(id, |entry| entry.state = state);
        self.tell();
    }

    fn output(&self, id: &str, line: &str) {
        let line = clip(line);
        if line.is_empty() {
            return;
        }
        self.with(id, |entry| {
            if entry.output.len() == LINES {
                entry.output.pop_front();
                entry.run_from = entry.run_from.saturating_sub(1);
            }
            entry.output.push_back(line);
        });
    }

    /// A line of DCC's own in the output, with its time.
    fn note(&self, id: &str, text: &str) {
        let now = chrono::Local::now().format("%d/%m %H:%M");
        self.output(id, &format!("[DCC {now}] {text}"));
    }

    fn note_start(&self, id: &str) {
        self.with(id, |entry| entry.run_from = entry.output.len());
        self.note(id, "Ligando…");
    }

    fn last_run(&self, id: &str) -> String {
        self.with(id, |entry| {
            let lines: Vec<&str> = entry
                .output
                .iter()
                .skip(entry.run_from)
                .map(String::as_str)
                .collect();
            lines.join("\n")
        })
        .unwrap_or_default()
    }

    fn has_access(&self, item: &Item, profile: Option<&str>) -> bool {
        self.store.access_files(&item.id).is_some() || own_profile(profile).is_some()
    }

    fn access_env(&self, id: &str) -> Vec<(String, String)> {
        let mut env = vec![
            ("AWS_EC2_METADATA_DISABLED".to_string(), "true".to_string()),
            ("AWS_PAGER".into(), String::new()),
        ];
        if let Some((config, credentials)) = self.store.access_files(id) {
            env.push(("AWS_CONFIG_FILE".into(), config.display().to_string()));
            env.push((
                "AWS_SHARED_CREDENTIALS_FILE".into(),
                credentials.display().to_string(),
            ));
            // What the command says of itself wins over this.
            if let Some(kept) = self.with(id, |entry| entry.item.access.clone()).flatten() {
                env.push(("AWS_PROFILE".into(), kept.profile));
            }
        }
        env
    }

    async fn install_aws(&self) -> Result<(), String> {
        let _one = self.installing.lock().await;
        if aws::installed() {
            return Ok(());
        }
        crate::machine_prepare::run_installer(&aws::installer()).await
    }

    pub fn list(&self) -> Vec<Listed> {
        self.entries()
            .iter()
            .map(|entry| Listed {
                id: entry.item.id.clone(),
                name: entry.item.name.clone(),
                command: entry.item.command.clone(),
                port: entry.item.port,
                access: entry.item.access.as_ref().map(|access| access.label.clone()),
                state: entry.state.clone(),
            })
            .collect()
    }

    pub fn lines(&self, id: &str) -> Option<Vec<String>> {
        self.with(id, |entry| entry.output.iter().cloned().collect())
    }

    /// Whose the port is, when it cannot be taken: another item's, on or
    /// off, or a program's.
    fn port_taken(&self, port: u16, id: Option<&str>) -> Option<String> {
        let entries = self.entries();
        let other = entries
            .iter()
            .find(|entry| entry.item.port == port && Some(entry.item.id.as_str()) != id);
        if let Some(other) = other {
            return Some(other.item.name.clone());
        }
        // Its own command has it.
        let own = entries.iter().any(|entry| {
            Some(entry.item.id.as_str()) == id
                && entry.item.port == port
                && entry.state.health().is_some()
                && entry.state != State::PortBusy
        });
        (!own && !probe::free(port)).then(String::new)
    }

    pub fn check(&self, question: &Question) -> Checked {
        let read = command::read(&question.command);
        let id = question.id.as_deref();
        let port = question.port.or(read.port.as_ref().map(|(port, _)| *port));
        let kept = id
            .and_then(|id| self.with(id, |entry| entry.item.access.clone()))
            .flatten();
        Checked {
            port_taken: port.and_then(|port| self.port_taken(port, id)),
            missing: read
                .program
                .clone()
                .filter(|program| !read.aws && !has_program(program)),
            aws: (read.aws && !read.own_key).then(|| AwsChecked {
                installed: aws::installed(),
                access: kept
                    .map(|access| access.label)
                    .or_else(|| own_profile(read.profile.as_deref())),
            }),
        }
    }

    /// Keeps `wanted` and turns it on.
    pub async fn save(self: &Arc<Self>, wanted: Wanted) -> Result<Listed, String> {
        let name = wanted.name.split_whitespace().collect::<Vec<_>>().join(" ");
        let command = wanted.command.trim().to_string();
        if command.is_empty() {
            return Err("Cole o comando.".into());
        }
        if wanted.port == 0 {
            return Err("Diga a porta que esse comando abre.".into());
        }
        let command = command::with_port(&command, wanted.port);
        let id = match wanted.id {
            Some(id) => {
                if self.with(&id, |_| ()).is_none() {
                    return Err("Isso não existe mais nesta máquina.".into());
                }
                id
            }
            None => uuid::Uuid::new_v4().simple().to_string(),
        };
        if let Some(other) = self
            .port_taken(wanted.port, Some(&id))
            .filter(|other| !other.is_empty())
        {
            return Err(format!("{other} já usa a porta {}.", wanted.port));
        }
        let mut running = self.running.lock().await;
        self.stop(&mut running, &id).await;
        if let Some(access) = &wanted.access {
            self.store.save_access(&id, access)?;
        }
        {
            let mut entries = self.entries();
            let access = wanted.access.map(|access| AccessKept {
                label: access.label,
                lasts: access.lasts,
                profile: access.profile,
            });
            let name = if name.is_empty() {
                format!("Porta {}", wanted.port)
            } else {
                name
            };
            match entries.iter_mut().find(|entry| entry.item.id == id) {
                Some(entry) => {
                    entry.item = Item {
                        name,
                        command,
                        port: wanted.port,
                        on: true,
                        access: access.or(entry.item.access.take()),
                        id: id.clone(),
                    }
                }
                None => entries.push(Entry {
                    item: Item {
                        id: id.clone(),
                        name,
                        command,
                        port: wanted.port,
                        on: true,
                        access,
                    },
                    state: State::Starting,
                    output: VecDeque::new(),
                    run_from: 0,
                }),
            }
        }
        self.keep_list()?;
        self.run(&mut running, &id);
        self.listed(&id)
    }

    fn listed(&self, id: &str) -> Result<Listed, String> {
        self.list()
            .into_iter()
            .find(|item| item.id == id)
            .ok_or_else(|| "Isso não existe mais nesta máquina.".into())
    }

    fn keep_list(&self) -> Result<(), String> {
        let items: Vec<Item> = self
            .entries()
            .iter()
            .map(|entry| entry.item.clone())
            .collect();
        self.store.save(&items)
    }

    fn run(self: &Arc<Self>, running: &mut HashMap<String, Running>, id: &str) {
        let Some(item) = self.with(id, |entry| {
            entry.state = State::Starting;
            entry.item.clone()
        }) else {
            return;
        };
        self.tell();
        let (stop, stopped) = watch::channel(false);
        let task = tokio::spawn(run::keep(self.clone(), item, stopped));
        running.insert(id.to_string(), Running { stop, task });
    }

    async fn stop(&self, running: &mut HashMap<String, Running>, id: &str) {
        let Some(kept) = running.remove(id) else {
            return;
        };
        let _ = kept.stop.send(true);
        let _ = kept.task.await;
        run::end_leftovers(Some(id));
    }

    /// "Ligar" (again, after what stopped it was solved) and "Parar".
    pub async fn turn(self: &Arc<Self>, id: &str, on: bool) -> Result<Listed, String> {
        let mut running = self.running.lock().await;
        self.stop(&mut running, id).await;
        self.with(id, |entry| entry.item.on = on)
            .ok_or("Isso não existe mais nesta máquina.")?;
        if on {
            self.run(&mut running, id);
        } else {
            self.set(id, State::Off);
        }
        self.keep_list()?;
        self.listed(id)
    }

    /// Stops it and forgets its command and its AWS access.
    pub async fn remove(&self, id: &str) -> Result<(), String> {
        let mut running = self.running.lock().await;
        self.stop(&mut running, id).await;
        self.entries().retain(|entry| entry.item.id != id);
        self.store.forget(id);
        self.tell();
        self.keep_list()
    }

    /// The AWS sign-in of an item, run here and shown on the desktop.
    pub fn sign_in(&self, id: &str) -> Result<crate::machine_sign_in::Flow, String> {
        let item = self
            .with(id, |entry| entry.item.clone())
            .ok_or("Isso não existe mais nesta máquina.")?;
        let mut env = self.access_env(id);
        if let Some(profile) = command::read(&item.command).profile {
            env.push(("AWS_PROFILE".into(), profile));
        }
        crate::machine_sign_in::shared().start("aws", Some(id.to_string()), env)
    }

    async fn start_kept(self: &Arc<Self>) {
        run::end_leftovers(None);
        let on: Vec<String> = self
            .entries()
            .iter()
            .filter(|entry| entry.item.on)
            .map(|entry| entry.item.id.clone())
            .collect();
        let mut running = self.running.lock().await;
        for id in on {
            self.run(&mut running, &id);
        }
        self.tell();
    }

    /// Ends every command, keeping which ones are on for the next start.
    async fn end_all(&self) {
        let mut running = self.running.lock().await;
        for kept in running.values() {
            let _ = kept.stop.send(true);
        }
        for (_, kept) in running.drain() {
            let _ = tokio::time::timeout(self.pace.end * 2, kept.task).await;
        }
    }
}

/// The profile of this machine's own `~/.aws` that a command would use.
fn own_profile(profile: Option<&str>) -> Option<String> {
    let name = profile.unwrap_or("default");
    let home = PathBuf::from(std::env::var_os("HOME")?);
    profiles(&home)
        .iter()
        .any(|kept| kept == name)
        .then(|| format!("Perfil {name} desta máquina"))
}

static SHARED: OnceLock<Arc<Keeper>> = OnceLock::new();

/// This machine's, once `start` ran; none on the person's computer.
pub fn shared() -> Option<Arc<Keeper>> {
    SHARED.get().cloned()
}

/// Brings back what was on (`dcc serve`).
pub async fn start() {
    let Some(home) = std::env::var_os("HOME") else {
        return;
    };
    let keeper = SHARED.get_or_init(|| {
        Keeper::new(
            PathBuf::from(home).join(".dcc/always-on"),
            run::Pace::default(),
            true,
        )
    });
    keeper.start_kept().await;
}

/// Before this server leaves: nothing it started stays behind.
pub async fn end() {
    if let Some(keeper) = shared() {
        let _ = tokio::time::timeout(Duration::from_secs(8), keeper.end_all()).await;
    }
}
