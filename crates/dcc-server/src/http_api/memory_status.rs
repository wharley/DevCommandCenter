//! How the memory shared with a machine is (`memory_exchange`), for its line
//! on the machine's page (`docs/mockups/memoria-na-maquina.html`, local),
//! and its switch:
//! - `GET /api/v1/machines/:id/memory` → `{state, …}` (`Status`); not found
//!   where this computer runs no memory;
//! - `POST …/memory` `{on}` → the same. Off, nothing goes either way and
//!   nothing is erased; on again, it goes on from where it stopped.

use std::collections::HashMap;
use std::sync::Mutex;

use dcc_core::ports::RepositoryRepo;
use dcc_infra::db::SqliteWorkspaceRepo;

use super::machine_lists::{lists, Reach};
use super::machine_tasks::operator;
use super::memory_exchange::shared;
use super::*;

/// Three passes without an answer; less is a machine starting again.
const LATE: i64 = 90;

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/machines/:id/memory", get(read).post(turn))
}

/// Whose memory did not answer.
#[derive(Debug)]
pub(super) enum Trouble {
    Here(String),
    There(String),
}

/// A history on its way, more than one piece of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Moving {
    project: String,
    /// Sent, and of how much; none while it comes from the machine.
    sent: Option<(usize, usize)>,
}

impl Moving {
    pub(super) fn sending(project: &str, sent: usize, total: usize) -> Self {
        Self {
            project: project.to_string(),
            sent: Some((sent.min(total), total)),
        }
    }

    pub(super) fn receiving(project: &str) -> Self {
        Self {
            project: project.to_string(),
            sent: None,
        }
    }
}

/// What the exchange with a machine last did.
#[derive(Clone, Debug, Default)]
struct Seen {
    /// The last pass that ended well, in Unix seconds.
    checked: Option<i64>,
    /// The last one did not; whether it was this computer's memory.
    failed_here: Option<bool>,
    moving: Option<Moving>,
}

fn seen() -> &'static Mutex<HashMap<String, Seen>> {
    static SEEN: OnceLock<Mutex<HashMap<String, Seen>>> = OnceLock::new();
    SEEN.get_or_init(Default::default)
}

fn saw(machine: &str, change: impl FnOnce(&mut Seen)) {
    if let Ok(mut seen) = seen().lock() {
        change(seen.entry(machine.to_string()).or_default());
    }
}

pub(super) fn moving(machine: &str, moving: Moving) {
    saw(machine, |seen| seen.moving = Some(moving));
}

pub(super) fn ended(machine: &str, done: &Result<(), Trouble>) {
    saw(machine, |seen| {
        seen.moving = None;
        match done {
            Ok(()) => {
                seen.checked = Some(now());
                seen.failed_here = None;
            }
            Err(trouble) => seen.failed_here = Some(matches!(trouble, Trouble::Here(_))),
        }
    });
}

fn on_again() -> &'static tokio::sync::Notify {
    static ON: OnceLock<tokio::sync::Notify> = OnceLock::new();
    ON.get_or_init(Default::default)
}

/// Until the person turns an exchange on.
pub(super) async fn turned_on() {
    on_again().notified().await;
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Status {
    Off,
    /// No project is on both sides.
    Apart,
    Away {
        waiting: usize,
    },
    /// Not looked at yet since this computer's DCC started.
    Checking,
    Sending {
        project: String,
        sent: usize,
        total: usize,
    },
    Receiving {
        project: String,
    },
    Failed {
        here: bool,
        last: Option<i64>,
    },
    Current {
        projects: Vec<String>,
        checked: i64,
    },
}

/// What `seen` of an exchange that is on, with a machine that answers.
fn told(seen: Seen, projects: Vec<String>, now: i64) -> Status {
    if let Some(Moving { project, sent }) = seen.moving {
        return match sent {
            Some((sent, total)) => Status::Sending {
                project,
                sent,
                total,
            },
            None => Status::Receiving { project },
        };
    }
    match (seen.failed_here, seen.checked) {
        (Some(here), last) if last.is_none_or(|last| now - last >= LATE) => {
            Status::Failed { here, last }
        }
        (_, Some(checked)) => Status::Current { projects, checked },
        (_, None) => Status::Checking,
    }
}

async fn status(backend: &HttpBackend, machine: &str) -> Result<Status, HttpApiError> {
    let failed = |error: dcc_core::CoreError| HttpApiError::internal(error.to_string());
    let there = lists()
        .all()
        .into_iter()
        .find(|tasks| tasks.machine == machine)
        .filter(|_| backend.sessions.shares_memory())
        .ok_or_else(|| HttpApiError::not_found("no memory is shared with this machine"))?;
    if backend
        .sessions
        .is_memory_kept_apart(machine)
        .map_err(failed)?
    {
        return Ok(Status::Off);
    }
    let here = SqliteWorkspaceRepo::open(&backend.workspace.db_path)
        .map_err(failed)?
        .list_repositories()
        .await
        .map_err(failed)?;
    let projects = shared(&here, &there.list.repositories);
    if projects.is_empty() {
        // Its projects are not known before it answers once.
        return Ok(match there.reach {
            Reach::Connecting => Status::Checking,
            _ => Status::Apart,
        });
    }
    if there.reach == Reach::Away {
        let mut waiting = 0;
        for project in &projects {
            let at = backend
                .sessions
                .memory_exchange(machine, project)
                .map_err(failed)?;
            waiting += backend
                .sessions
                .memory_waiting(machine, project, &at.sent)
                .await
                .map_err(failed)?;
        }
        return Ok(Status::Away { waiting });
    }
    let name = |project: &String| {
        here.iter()
            .find(|repository| &repository.project_id.0 == project)
            .map_or_else(|| project.clone(), |repository| repository.name.clone())
    };
    let mut seen = seen()
        .lock()
        .ok()
        .and_then(|seen| seen.get(machine).cloned())
        .unwrap_or_default();
    if let Some(moving) = &mut seen.moving {
        moving.project = name(&moving.project);
    }
    Ok(told(seen, projects.iter().map(name).collect(), now()))
}

async fn read(
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    State(backend): State<Arc<HttpBackend>>,
    Path(id): Path<String>,
) -> Result<Json<Status>, HttpApiError> {
    operator(&device)?;
    status(&backend, &id).await.map(Json)
}

#[derive(Deserialize)]
struct TurnInput {
    on: bool,
}

async fn turn(
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    State(backend): State<Arc<HttpBackend>>,
    Path(id): Path<String>,
    Json(input): Json<TurnInput>,
) -> Result<Json<Status>, HttpApiError> {
    operator(&device)?;
    backend
        .sessions
        .keep_memory_apart(&id, !input.on)
        .map_err(|error| HttpApiError::internal(error.to_string()))?;
    if input.on {
        // What was seen before it was off says nothing of now.
        saw(&id, |seen| *seen = Seen::default());
        on_again().notify_one();
    }
    status(&backend, &id).await.map(Json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_silence_is_not_a_failure() {
        let say = |seen: Seen| told(seen, vec!["app".into()], 1000);
        assert_eq!(say(Seen::default()), Status::Checking);
        let seen = |checked, failed_here| Seen {
            checked,
            failed_here,
            moving: None,
        };
        let current = Status::Current {
            projects: vec!["app".into()],
            checked: 950,
        };
        assert_eq!(say(seen(Some(950), None)), current);
        assert_eq!(say(seen(Some(950), Some(false))), current);
        assert_eq!(
            say(seen(Some(900), Some(false))),
            Status::Failed {
                here: false,
                last: Some(900)
            }
        );
        assert_eq!(
            say(seen(None, Some(true))),
            Status::Failed {
                here: true,
                last: None
            }
        );
    }

    #[test]
    fn a_history_on_its_way_says_how_much_went() {
        let seen = Seen {
            moving: Some(Moving::sending("app", 2100, 5400)),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_value(told(seen, Vec::new(), 0)).unwrap(),
            json!({ "state": "sending", "project": "app", "sent": 2100, "total": 5400 })
        );
    }
}
