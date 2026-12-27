//! Each paired machine's tasks as it last listed them, and whether it is
//! answering (`docs/PLANO_TAREFAS_NA_MAQUINA.md`, F4). One follower per
//! machine, here in the server, for every reader: the app's task list, the
//! phone's home, the menu bar, the agent's overview, and the forwarding of a
//! task's requests to the machine that owns it (Orca's desktop relay keeps
//! each paired server's last rows the same way).
//!
//! A follower reads the machine's `GET /api/v1/task-list` again on each
//! event of its `lifecycle` stream, and every 30 s while the stream is quiet
//! (Superset polls 30 s). The last list is kept in
//! `~/.dcc/machine-lists/<id>.json`, so a machine that does not answer
//! still shows its tasks, marked away. A change is announced on this
//! server's own stream as `event: machine-lists`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::*;
use crate::machine_link::StreamItem;
use crate::task_list::TaskList;

/// Read again at least this often.
const EVERY: Duration = Duration::from_secs(30);
/// A machine that did not answer is tried again after this.
const RETRY: Duration = Duration::from_secs(5);
/// The paired machines are read again this often.
const MACHINES_EVERY: Duration = Duration::from_secs(30);
/// One read of a machine's list.
const READ_DEADLINE: Duration = Duration::from_secs(15);
/// The machine's own lifecycle stream.
/// With the moments that notify phones (`machine_alerts`).
const LIFECYCLE_STREAM: &str = "/api/v1/events/stream?kinds=lifecycle&alerts=live";
/// The same when coming back: first the moments missed meanwhile.
const LIFECYCLE_STREAM_AGAIN: &str = "/api/v1/events/stream?kinds=lifecycle&alerts=replay";

/// Whether a machine answers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reach {
    #[default]
    Connecting,
    Online,
    Away,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineTasks {
    pub machine: String,
    pub name: String,
    pub reach: Reach,
    /// When the list was last read (RFC 3339); none before the first read.
    pub read_at: Option<String>,
    pub list: TaskList,
}

/// One conversation of a machine, as its list names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachineConversation {
    pub task: String,
    pub title: String,
    pub provider_id: String,
}

/// What is kept on disk of a machine's list (the app reads the same file
/// at launch, before this server answers).
#[derive(Default, Serialize, Deserialize)]
struct Kept {
    name: String,
    list: TaskList,
}

/// The machines' lists, as the followers last read them.
#[derive(Default)]
pub(crate) struct MachineLists {
    state: Mutex<HashMap<String, MachineTasks>>,
}

impl MachineLists {
    pub(crate) fn all(&self) -> Vec<MachineTasks> {
        let mut all: Vec<MachineTasks> = self
            .state
            .lock()
            .map(|state| state.values().cloned().collect())
            .unwrap_or_default();
        all.sort_by(|left, right| left.machine.cmp(&right.machine));
        all
    }

    /// The machine a task is on, by the task's id.
    pub(crate) fn machine_of_task(&self, workspace_id: &str) -> Option<String> {
        let state = self.state.lock().ok()?;
        state
            .values()
            .find(|tasks| {
                tasks
                    .list
                    .workspaces
                    .iter()
                    .any(|workspace| workspace.id.0 == workspace_id)
            })
            .map(|tasks| tasks.machine.clone())
    }

    /// The machine a session is on, and its task, by the session's id.
    pub(crate) fn machine_of_session(&self, session_id: &str) -> Option<(String, String)> {
        let state = self.state.lock().ok()?;
        state.values().find_map(|tasks| {
            tasks.list.sessions.iter().find_map(|(task, sessions)| {
                sessions
                    .iter()
                    .any(|summary| summary.session.id.0 == session_id)
                    .then(|| (tasks.machine.clone(), task.clone()))
            })
        })
    }

    /// The conversation `session_id` of `machine`: its task, the task's name
    /// and the provider. None when that machine has no such conversation.
    pub(crate) fn conversation_on(
        &self,
        machine: &str,
        session_id: &str,
    ) -> Option<MachineConversation> {
        let state = self.state.lock().ok()?;
        let tasks = state.get(machine)?;
        let (task, provider_id) = tasks.list.sessions.iter().find_map(|(task, sessions)| {
            let found = sessions
                .iter()
                .find(|summary| summary.session.id.0 == session_id)?;
            Some((task.clone(), found.session.provider_id.clone()))
        })?;
        let title = tasks
            .list
            .workspaces
            .iter()
            .find(|workspace| workspace.id.0 == task)
            .map(|workspace| {
                workspace
                    .name
                    .clone()
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or_else(|| workspace.base_branch.clone())
            })
            .unwrap_or_default();
        Some(MachineConversation {
            task,
            title,
            provider_id,
        })
    }

    /// A machine's name and whether it answers.
    pub(crate) fn reach_of(&self, machine: &str) -> Option<(String, Reach)> {
        let state = self.state.lock().ok()?;
        let tasks = state.get(machine)?;
        Some((tasks.name.clone(), tasks.reach))
    }

    /// Whether a machine is paired (and followed) here.
    pub(crate) fn is_paired(&self, machine: &str) -> bool {
        self.paired(machine)
    }

    fn paired(&self, machine: &str) -> bool {
        self.state
            .lock()
            .is_ok_and(|state| state.contains_key(machine))
    }

    /// Adds a machine (its kept list first); false when already there.
    fn add(&self, machine: &str, name: &str) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        if let Some(known) = state.get_mut(machine) {
            if !name.is_empty() {
                known.name = name.to_string();
            }
            return false;
        }
        let kept = read_kept(machine).unwrap_or_default();
        state.insert(
            machine.to_string(),
            MachineTasks {
                machine: machine.to_string(),
                name: if name.is_empty() {
                    kept.name
                } else {
                    name.to_string()
                },
                reach: Reach::Connecting,
                read_at: kept_at(machine),
                list: kept.list,
            },
        );
        true
    }

    fn forget(&self, machine: &str) {
        if let Ok(mut state) = self.state.lock() {
            state.remove(machine);
        }
        if let Some(path) = kept_path(machine) {
            let _ = std::fs::remove_file(path);
        }
        if let Some(path) = answers_path(machine) {
            let _ = std::fs::remove_file(path);
        }
        super::machine_join::forget(machine);
    }

    /// Changes a machine's entry; true when what readers see moved.
    fn set(&self, machine: &str, change: impl FnOnce(&mut MachineTasks)) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        let Some(tasks) = state.get_mut(machine) else {
            return false;
        };
        let before = (tasks.reach, serde_json::to_value(&tasks.list).ok());
        change(tasks);
        before != (tasks.reach, serde_json::to_value(&tasks.list).ok())
    }

    #[cfg(test)]
    pub(crate) fn set_for_tests(&self, lists: Vec<MachineTasks>) {
        if let Ok(mut state) = self.state.lock() {
            *state = lists
                .into_iter()
                .map(|tasks| (tasks.machine.clone(), tasks))
                .collect();
        }
    }
}

/// The machines' lists, one for the process (the menu bar and the agents'
/// tools read them too, outside the HTTP API); empty until the followers
/// start.
pub(crate) fn lists() -> &'static MachineLists {
    static LISTS: std::sync::OnceLock<MachineLists> = std::sync::OnceLock::new();
    LISTS.get_or_init(Default::default)
}

/// Starts following the paired machines for the life of the process.
pub(crate) fn start(backend: Arc<HttpBackend>) {
    static STARTED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }
    crate::runtime::spawn(watch_machines(backend));
}

/// Follows every paired machine; forgets one that is no longer paired.
async fn watch_machines(backend: Arc<HttpBackend>) {
    let mut following: HashSet<String> = HashSet::new();
    loop {
        match backend.machines().list().await {
            Ok(machines) => {
                let lists = lists();
                let paired: HashSet<String> = machines.iter().map(|m| m.id.clone()).collect();
                let known: Vec<String> = lists.all().into_iter().map(|t| t.machine).collect();
                for gone in known.iter().filter(|id| !paired.contains(*id)) {
                    following.remove(gone);
                    lists.forget(gone);
                    machine_phones::gone(gone);
                    machine_requests::gone(&backend, gone);
                    announce(&backend);
                }
                for machine in machines {
                    if lists.add(&machine.id, &machine.name) {
                        announce(&backend);
                    }
                    if following.insert(machine.id.clone()) {
                        crate::runtime::spawn(follow(backend.clone(), machine.id));
                    }
                }
            }
            Err(error) => eprintln!("[DCC][machine-lists] {error}"),
        }
        // A phone paired or revoked by another way in than this API's.
        machine_phones::settle_soon(&backend);
        tokio::time::sleep(MACHINES_EVERY).await;
    }
}

/// One machine, while it is paired.
async fn follow(backend: Arc<HttpBackend>, machine: String) {
    let lists = lists();
    // Away stays away while it is tried again (T3's "Environment
    // disconnected" until it answers); connecting is only the first contact.
    let mut listened = false;
    while lists.paired(&machine) {
        if !read_list(&backend, &machine).await {
            mark_away(&backend, &machine);
            tokio::time::sleep(RETRY).await;
            continue;
        }
        let stream = if listened {
            LIFECYCLE_STREAM_AGAIN
        } else {
            LIFECYCLE_STREAM
        };
        listened |= listen(&backend, &machine, stream).await;
    }
}

/// Reads a machine's list into the state and onto disk; false when the
/// machine did not answer.
pub(crate) async fn read_list(backend: &Arc<HttpBackend>, machine: &str) -> bool {
    let answer = backend
        .machines()
        .request_within(
            machine,
            "GET",
            "/api/v1/task-list",
            BTreeMap::new(),
            Vec::new(),
            READ_DEADLINE,
        )
        .await;
    let Some(list) = answer
        .ok()
        .filter(|answer| (200..300).contains(&answer.status))
        .and_then(|answer| serde_json::from_slice::<TaskList>(&answer.body).ok())
    else {
        return false;
    };
    let lists = lists();
    let mut name = String::new();
    let moved = lists.set(machine, |tasks| {
        tasks.reach = Reach::Online;
        tasks.read_at = Some(chrono::Utc::now().to_rfc3339());
        tasks.list = list.clone();
        name = tasks.name.clone();
    });
    if moved {
        let kept = Kept { name, list };
        let _ = tokio::task::spawn_blocking({
            let machine = machine.to_string();
            move || write_kept(&machine, &kept)
        })
        .await;
        announce(backend);
    } else {
        still_as_kept(machine);
    }
    true
}

fn mark_away(backend: &Arc<HttpBackend>, machine: &str) {
    machine_requests::gone(backend, machine);
    if lists().set(machine, |tasks| tasks.reach = Reach::Away) {
        announce(backend);
    }
}

/// Reads the list again on each lifecycle event, and every 30 s; returns
/// when the stream ends or the machine stops answering, saying whether there
/// was a stream.
async fn listen(backend: &Arc<HttpBackend>, machine: &str, stream: &str) -> bool {
    let Ok(mut events) = backend.machines().subscribe(machine, stream).await else {
        // No stream: read again in a while all the same.
        tokio::time::sleep(EVERY).await;
        return false;
    };
    // After listening, so nothing falls between the two.
    machine_requests::read(backend, machine).await;
    machine_phones::contact(backend, machine);
    let alerts = machine_alerts::follow(backend, machine);
    loop {
        if !lists().paired(machine) {
            return true;
        }
        let changed = match tokio::time::timeout(EVERY, events.recv()).await {
            Ok(Some(StreamItem::Event(event))) if event.event == machine_alerts::EVENT => {
                let _ = alerts.send(event.data);
                false
            }
            Ok(Some(StreamItem::Event(event))) if event.event == "agent-requests" => {
                machine_requests::receive(backend, machine, &event.data);
                false
            }
            Ok(Some(StreamItem::Event(event))) if event.event == machine_requests::OPENED => {
                machine_requests::opened(machine, event.data);
                false
            }
            Ok(Some(StreamItem::Event(_))) => true,
            Ok(Some(StreamItem::End(_)) | None) => {
                mark_away(backend, machine);
                return true;
            }
            // Quiet for 30 s: read again all the same.
            Err(_) => true,
        };
        if changed && !read_list(backend, machine).await {
            mark_away(backend, machine);
            return true;
        }
    }
}

/// `event: machine-lists` on this server's stream: the readers read again.
pub(super) fn announce(backend: &HttpBackend) {
    let _ = backend.events.send(HttpStreamItem {
        payload: HttpStreamPayload::MachineLists,
        durable: None,
    });
}

fn kept_path(machine: &str) -> Option<PathBuf> {
    let safe: String = machine
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    (!safe.is_empty()).then(|| {
        home.join(".dcc")
            .join("machine-lists")
            .join(format!("{safe}.json"))
    })
}

/// The machine's last answers to the phone's home routes (`machine_join`).
pub(super) fn answers_path(machine: &str) -> Option<PathBuf> {
    Some(kept_path(machine)?.with_extension("answers.json"))
}

fn read_kept(machine: &str) -> Option<Kept> {
    serde_json::from_slice(&std::fs::read(kept_path(machine)?).ok()?).ok()
}

/// When the kept list was last read from the machine: the file's own time.
fn kept_at(machine: &str) -> Option<String> {
    let at = std::fs::metadata(kept_path(machine)?)
        .ok()?
        .modified()
        .ok()?;
    Some(chrono::DateTime::<chrono::Utc>::from(at).to_rfc3339())
}

/// Read again and the same: the kept list stays, as of now.
fn still_as_kept(machine: &str) {
    let file =
        kept_path(machine).and_then(|path| std::fs::File::options().append(true).open(path).ok());
    if let Some(file) = file {
        let _ = file.set_modified(std::time::SystemTime::now());
    }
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

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/machine-lists", get(list))
        .route("/api/v1/machine-lists/:id/read", post(read_now))
}

/// `GET /api/v1/machine-lists`: every paired machine's list and reach.
async fn list() -> Json<Value> {
    Json(json!({ "machines": lists().all() }))
}

/// `POST /api/v1/machine-lists/:id/read`: reads one machine's list now,
/// after a change made from here to one of its tasks.
async fn read_now(
    State(backend): State<Arc<HttpBackend>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, HttpApiError> {
    if !lists().paired(&id) {
        return Err(HttpApiError::NotFound("máquina não pareada".into()));
    }
    let read = read_list(&backend, &id).await;
    if !read {
        mark_away(&backend, &id);
    }
    Ok(Json(json!({ "read": read })))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use dcc_core::domain::project::ProjectId;
    use dcc_core::domain::session::{
        Session, SessionId, SessionProjection, SessionState, WorkspaceSessionSummary,
    };
    use dcc_core::domain::thread::{Thread, ThreadId};
    use dcc_core::domain::workspace::{Workspace, WorkspaceId, WorkspaceState};

    pub(in super::super) fn task(id: &str) -> Workspace {
        Workspace {
            id: WorkspaceId(id.into()),
            project_id: ProjectId("p".into()),
            name: Some(id.into()),
            root_path: "/home/dcc/repo".into(),
            base_branch: "main".into(),
            worktree_path: None,
            source: None,
            state: WorkspaceState::Ready,
            setup_report: None,
            pinned_at: None,
            snoozed_until: None,
            reopened_at: None,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    pub(in super::super) fn conversation(id: &str, task: &str) -> WorkspaceSessionSummary {
        let session = Session {
            id: SessionId(id.into()),
            project_id: ProjectId("p".into()),
            workspace_id: WorkspaceId(task.into()),
            additional_workspace_ids: Vec::new(),
            provider_id: "claude_code".into(),
            model: None,
            provider_runtime: None,
            working_directory_override: None,
            state: SessionState::Active,
            created_at: String::new(),
            updated_at: String::new(),
        };
        WorkspaceSessionSummary {
            thread: Thread {
                id: ThreadId(format!("t-{id}")),
                project_id: ProjectId("p".into()),
                session_id: Some(SessionId(id.into())),
                title: String::new(),
                archived_at: None,
            },
            projection: SessionProjection {
                session_id: SessionId(id.into()),
                project_id: ProjectId("p".into()),
                workspace_id: WorkspaceId(task.into()),
                provider_id: "claude_code".into(),
                model: None,
                state: SessionState::Active,
                active_turn_id: None,
                turn_count: 0,
                checkpoint_count: 0,
                created_at: String::new(),
                updated_at: String::new(),
            },
            session,
            last_turn_prompt: None,
            last_turn_state: None,
            last_turn_started_at: None,
            last_turn_completed_at: None,
            last_turn_awaiting_user: None,
            last_turn_awaiting_since: None,
            usage_limit: None,
            goal: None,
        }
    }

    fn machine_with(task_id: &str, session: &str) -> MachineTasks {
        let mut list = TaskList::default();
        list.workspaces.push(task(task_id));
        list.sessions
            .insert(task_id.to_string(), vec![conversation(session, task_id)]);
        MachineTasks {
            machine: "vps".into(),
            name: "VPS".into(),
            reach: Reach::Online,
            read_at: None,
            list,
        }
    }

    #[test]
    fn a_task_and_its_session_are_found_on_their_machine() {
        let lists = MachineLists::default();
        lists.set_for_tests(vec![machine_with("task-1", "session-1")]);
        assert_eq!(lists.machine_of_task("task-1").as_deref(), Some("vps"));
        assert_eq!(
            lists.machine_of_session("session-1"),
            Some(("vps".into(), "task-1".into()))
        );
        let conversation = lists.conversation_on("vps", "session-1").unwrap();
        assert_eq!(
            (conversation.task.as_str(), conversation.title.as_str()),
            ("task-1", "task-1")
        );
        assert_eq!(lists.conversation_on("other", "session-1"), None);
        assert_eq!(lists.reach_of("vps"), Some(("VPS".into(), Reach::Online)));
        assert_eq!(lists.machine_of_task("here"), None);
        assert_eq!(lists.machine_of_session("here"), None);
    }

    #[test]
    fn only_a_change_counts_as_one() {
        let lists = MachineLists::default();
        lists.set_for_tests(vec![machine_with("task-1", "session-1")]);
        assert!(!lists.set("vps", |tasks| tasks.reach = Reach::Online));
        assert!(lists.set("vps", |tasks| tasks.reach = Reach::Away));
        assert!(!lists.set("elsewhere", |tasks| tasks.reach = Reach::Away));
    }
}
