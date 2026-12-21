//! The memory of a project worked on here and on a paired machine is one:
//! what is said on either side reaches the other by itself. This computer
//! does the asking, on the connection it already has: every 30 s, while the
//! machine answers, it sends what the machine does not have and brings what
//! it has not seen. The first time that is the whole history; with the
//! machine away, what is missing waits for it.
//!
//! A project is shared when both sides have it with the same id and the same
//! repository; one that is only here never leaves.
//!
//! `POST /api/v1/memory/exchange/{read,store}` is the machine's side.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use dcc_core::domain::repository::{remote_key, Repository};
use dcc_core::ports::RepositoryRepo;
use dcc_infra::db::{MemoryExchange, SqliteWorkspaceRepo};
use dcc_infra::memory_exchange::{Said, Slice};

use super::machine_lists::{lists, Reach};
use super::machine_tasks::machine_json;
use super::memory_status::{self, Moving, Trouble};
use super::*;

const READ: &str = "/api/v1/memory/exchange/read";
const STORE: &str = "/api/v1/memory/exchange/store";
const EVERY: Duration = Duration::from_secs(30);
/// One answer stops taking projects past this; the rest comes in the next.
const ANSWER_BYTES: usize = 1024 * 1024;

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route(READ, post(read))
        .route(STORE, post(store))
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadInput {
    /// The computer asking: what came from it is left out.
    peer: String,
    /// Where each project's reading starts.
    after: HashMap<String, String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoreInput {
    peer: String,
    project_id: String,
    said: Vec<Said>,
}

async fn read(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<ReadInput>,
) -> Result<Json<HashMap<String, Slice>>, HttpApiError> {
    let mut slices = HashMap::new();
    let mut bytes = 0;
    for (project, after) in input.after {
        if bytes > ANSWER_BYTES {
            break;
        }
        let slice = backend
            .sessions
            .memory_for_peer(&input.peer, &project, &after)
            .await
            .map_err(|error| HttpApiError::service_unavailable(error.to_string()))?;
        bytes += slice.said.iter().map(|said| said.text.len()).sum::<usize>();
        slices.insert(project, slice);
    }
    Ok(Json(slices))
}

async fn store(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<StoreInput>,
) -> Result<Json<Value>, HttpApiError> {
    backend
        .sessions
        .memory_from_peer(&input.peer, &input.project_id, input.said)
        .await
        .map_err(|error| HttpApiError::service_unavailable(error.to_string()))?;
    Ok(Json(json!({ "ok": true })))
}

/// Shares with every paired machine, for the life of the process.
pub(crate) fn start(backend: Arc<HttpBackend>) {
    crate::runtime::spawn(async move {
        let projects = match SqliteWorkspaceRepo::open(&backend.workspace.db_path) {
            Ok(projects) => projects,
            Err(error) => {
                eprintln!("[DCC] memory not shared: {error}");
                return;
            }
        };
        // The last thing that went wrong with each, said once.
        let mut told: HashMap<String, String> = HashMap::new();
        loop {
            tokio::select! {
                _ = tokio::time::sleep(EVERY) => {}
                _ = memory_status::turned_on() => {}
            }
            if !backend.sessions.shares_memory() {
                continue;
            }
            for machine in lists().all() {
                if machine.reach != Reach::Online || !shares(&backend, &machine.machine) {
                    continue;
                }
                let shared = match projects.list_repositories().await {
                    Ok(here) => shared(&here, &machine.list.repositories),
                    Err(_) => continue,
                };
                let done = exchange(&backend, &machine.machine, shared).await;
                memory_status::ended(&machine.machine, &done);
                match done {
                    Ok(()) => {
                        told.remove(&machine.machine);
                    }
                    Err(Trouble::Here(error) | Trouble::There(error)) => {
                        if told.get(&machine.machine) != Some(&error) {
                            eprintln!("[DCC] memory not shared with {}: {error}", machine.name);
                            told.insert(machine.machine, error);
                        }
                    }
                }
            }
        }
    });
}

/// Whether the person left the exchange with a machine on.
fn shares(backend: &HttpBackend, machine: &str) -> bool {
    matches!(backend.sessions.is_memory_kept_apart(machine), Ok(false))
}

/// The projects both computers have.
pub(super) fn shared(here: &[Repository], there: &[Repository]) -> Vec<String> {
    let key = |repository: &Repository| repository.remote_url.as_deref().and_then(remote_key);
    let mut projects: Vec<String> = here
        .iter()
        .filter(|mine| {
            key(mine).is_some()
                && there
                    .iter()
                    .any(|theirs| theirs.project_id == mine.project_id && key(theirs) == key(mine))
        })
        .map(|repository| repository.project_id.0.clone())
        .collect();
    projects.sort();
    projects.dedup();
    projects
}

/// Goes on from where the two memories are; one that was started over since
/// gets everything again.
fn go_on(at: MemoryExchange, here: &str, there: &str) -> MemoryExchange {
    let over = |was: &str, is: &str| !was.is_empty() && was != is;
    MemoryExchange {
        sent: if over(&at.there, there) {
            String::new()
        } else {
            at.sent
        },
        received: if over(&at.here, here) {
            String::new()
        } else {
            at.received
        },
        here: here.to_string(),
        there: there.to_string(),
    }
}

/// Until neither side has more of the projects `waiting` for the other.
async fn exchange(
    backend: &HttpBackend,
    machine: &str,
    mut waiting: Vec<String>,
) -> Result<(), Trouble> {
    let text = |error: dcc_core::CoreError| Trouble::Here(error.to_string());
    // What each long sending has sent, and of how much.
    let mut sending: HashMap<String, (HashSet<String>, usize)> = HashMap::new();
    if waiting.is_empty() {
        return Ok(());
    }
    let peer = backend
        .machines()
        .this_fingerprint()
        .await
        .map_err(|error| Trouble::Here(error.to_string()))?;
    let sessions = &backend.sessions;
    while !waiting.is_empty() && shares(backend, machine) {
        let mut after = HashMap::new();
        for project in &waiting {
            let at = sessions.memory_exchange(machine, project).map_err(text)?;
            after.insert(project.clone(), at.received);
        }
        let question = json!(ReadInput {
            peer: peer.clone(),
            after,
        });
        let answer = machine_json(backend, machine, "POST", READ, Some(&question))
            .await
            .map_err(Trouble::There)?;
        let mut answer: HashMap<String, Slice> =
            serde_json::from_value(answer).map_err(|error| Trouble::There(error.to_string()))?;
        if answer.is_empty() {
            return Err(Trouble::There("the machine shared no project".into()));
        }
        let mut left = Vec::new();
        for project in waiting {
            let Some(theirs) = answer.remove(&project) else {
                left.push(project);
                continue;
            };
            let before = sessions.memory_exchange(machine, &project).map_err(text)?;
            let mut mine = sessions
                .memory_for_peer(machine, &project, &before.sent)
                .await
                .map_err(text)?;
            let mut at = go_on(before.clone(), &mine.memory, &theirs.memory);
            if at.sent.is_empty() && !before.sent.is_empty() {
                sessions
                    .forget_memory_from_peer(machine, &project)
                    .map_err(text)?;
                mine = sessions
                    .memory_for_peer(machine, &project, &at.sent)
                    .await
                    .map_err(text)?;
            }
            if mine.more && !sending.contains_key(&project) {
                let total = sessions
                    .memory_waiting(machine, &project, &at.sent)
                    .await
                    .map_err(text)?;
                sending.insert(project.clone(), (HashSet::new(), total));
            }
            if let Some((sent, total)) = &sending.get(&project) {
                memory_status::moving(machine, Moving::sending(&project, sent.len(), *total));
            } else if theirs.more {
                memory_status::moving(machine, Moving::receiving(&project));
            }
            let again = at.received != before.received;
            if !again {
                sessions
                    .memory_from_peer(machine, &project, theirs.said)
                    .await
                    .map_err(text)?;
                at.received = theirs.next;
            }
            if let Some((sent, _)) = sending.get_mut(&project) {
                sent.extend(mine.said.iter().map(Said::key));
            }
            if !mine.said.is_empty() {
                let body = json!(StoreInput {
                    peer: peer.clone(),
                    project_id: project.clone(),
                    said: mine.said,
                });
                machine_json(backend, machine, "POST", STORE, Some(&body))
                    .await
                    .map_err(Trouble::There)?;
            }
            at.sent = mine.next;
            if at != before {
                sessions
                    .save_memory_exchange(machine, &project, &at)
                    .map_err(text)?;
            }
            if again || theirs.more || mine.more {
                left.push(project);
            }
        }
        waiting = left;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repository(project: &str, remote: Option<&str>) -> Repository {
        serde_json::from_value(json!({
            "id": format!("/{project}"),
            "projectId": project,
            "name": project,
            "displayName": project,
            "rootPath": format!("/{project}"),
            "baseBranch": "main",
            "remoteUrl": remote,
            "createdAt": "",
            "updatedAt": "",
        }))
        .unwrap()
    }

    #[test]
    fn only_the_same_repository_on_both_sides_is_shared() {
        let here = [
            repository("app", Some("git@github.com:acme/app.git")),
            repository("api", Some("git@github.com:acme/api.git")),
            repository("only-here", Some("git@github.com:acme/only.git")),
            repository("local", None),
        ];
        let there = [
            repository("app", Some("https://github.com/Acme/app")),
            // Another company's "api".
            repository("api", Some("https://github.com/other/api")),
            repository("local", None),
        ];
        assert_eq!(shared(&here, &there), ["app"]);
    }

    #[test]
    fn a_memory_started_over_gets_everything_again() {
        let at = MemoryExchange {
            sent: "09".into(),
            received: "05".into(),
            here: "A".into(),
            there: "B".into(),
        };
        assert_eq!(go_on(at.clone(), "A", "B"), at);
        assert_eq!(go_on(at.clone(), "A", "C").sent, "");
        assert_eq!(go_on(at.clone(), "A", "").sent, "");
        assert_eq!(go_on(at.clone(), "Z", "B").received, "");
        // The first sending makes the project there.
        let first = MemoryExchange {
            there: String::new(),
            ..at.clone()
        };
        assert_eq!(go_on(first, "A", "B").sent, "09");
    }
}
