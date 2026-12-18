//! The phone's home, asked of this computer, with each paired machine's
//! own tasks in it (`docs/PLANO_TAREFAS_NA_MAQUINA.md`, F4). A machine runs
//! this same server, so it answers the same route in the same shape; each
//! of its rows comes back stamped with the machine (`machine`, `machineId`,
//! `machineReach`), and this computer's copies of a machine's tasks are
//! left out of its own answer (their machine lists them).
//!
//! A machine is asked with `own=1`, so it answers for its own tasks only
//! (two DCCs paired both ways never ask each other in a circle). It has a
//! short deadline and never holds the answer up; without an answer, its
//! last one stands, marked away (Orca's desktop relay: a paired server's
//! read never holds the local listing open; its last rows stay). The last
//! answers are kept on disk too, next to the machine's list
//! (`~/.dcc/machine-lists/<id>.answers.json`), so they outlive a restart.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::Duration;

use super::machine_lists::{lists, Reach};
use super::*;

/// One machine's read, on the phone's poll.
const DEADLINE: Duration = Duration::from_secs(3);
/// Its catalog: it asks each of its agents for their models (seconds), and
/// only a new task or a thread asks for it, never the home's poll.
const CATALOG_DEADLINE: Duration = Duration::from_secs(20);

/// A machine's answer to the route, with what to stamp its rows with.
pub(super) struct Answer {
    pub machine: String,
    pub name: String,
    pub reach: Reach,
    pub value: Value,
}

/// Each machine's last answer to each route.
type Answers = HashMap<String, Value>;

/// Each machine's last answers, read from disk the first time it is needed.
fn kept() -> &'static Mutex<HashMap<String, Answers>> {
    static KEPT: std::sync::OnceLock<Mutex<HashMap<String, Answers>>> = std::sync::OnceLock::new();
    KEPT.get_or_init(Default::default)
}

/// The machine's last answer to `path`.
fn last_answer(machine: &str, path: &str) -> Option<Value> {
    let mut kept = kept().lock().ok()?;
    let answers = kept
        .entry(machine.to_string())
        .or_insert_with(|| read_answers(machine).unwrap_or_default());
    answers.get(path).cloned()
}

/// Keeps a fresh answer; written to disk only when it changed.
fn keep(machine: &str, path: &str, value: &Value) {
    let Ok(mut kept) = kept().lock() else {
        return;
    };
    let answers = kept
        .entry(machine.to_string())
        .or_insert_with(|| read_answers(machine).unwrap_or_default());
    if answers.get(path) == Some(value) {
        return;
    }
    answers.insert(path.to_string(), value.clone());
    let (machine, answers) = (machine.to_string(), answers.clone());
    tokio::task::spawn_blocking(move || write_answers(&machine, &answers));
}

fn read_answers(machine: &str) -> Option<Answers> {
    let path = super::machine_lists::answers_path(machine)?;
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn write_answers(machine: &str, answers: &Answers) {
    let Some(path) = super::machine_lists::answers_path(machine) else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(bytes) = serde_json::to_vec(answers) {
        let partial = path.with_extension("partial");
        if std::fs::write(&partial, bytes).is_ok() {
            let _ = std::fs::rename(partial, path);
        }
    }
}

/// A machine no longer paired: its answers go with it.
pub(super) fn forget(machine: &str) {
    if let Ok(mut kept) = kept().lock() {
        kept.remove(machine);
    }
}

/// `path` as a machine is asked it: for its own tasks only.
fn own(path: &str) -> String {
    let joiner = if path.contains('?') { '&' } else { '?' };
    format!("{path}{joiner}own=1")
}

/// Every paired machine's answer to `path` (a GET of this API), the fresh
/// one or the last one kept.
pub(super) async fn ask_all(backend: &HttpBackend, path: &str, deadline: Duration) -> Vec<Answer> {
    let asks = lists().all().into_iter().map(|machine| async move {
        let mut reach = machine.reach;
        // Only a machine that answers now is asked; one still connecting or
        // away gives its last answer, without holding the reply up.
        let fresh = if reach != Reach::Online {
            None
        } else {
            let (machines, asked) = (backend.machines(), own(path));
            let ask = machines.request_within(
                &machine.machine,
                "GET",
                &asked,
                BTreeMap::new(),
                Vec::new(),
                deadline,
            );
            // The deadline is the whole ask's: reaching its channel too.
            tokio::time::timeout(deadline, ask)
                .await
                .ok()
                .and_then(Result::ok)
                .filter(|answer| (200..300).contains(&answer.status))
                .and_then(|answer| serde_json::from_slice::<Value>(&answer.body).ok())
        };
        let value = match fresh {
            Some(value) => {
                keep(&machine.machine, path, &value);
                value
            }
            None => {
                if reach == Reach::Online {
                    reach = Reach::Away;
                }
                last_answer(&machine.machine, path)?
            }
        };
        Some(Answer {
            machine: machine.machine,
            name: machine.name,
            reach,
            value,
        })
    });
    futures::future::join_all(asks)
        .await
        .into_iter()
        .flatten()
        .collect()
}

/// A row of `answer`'s machine, saying so.
pub(super) fn stamp(row: &mut Value, answer: &Answer) {
    if let Some(row) = row.as_object_mut() {
        row.insert("machine".into(), json!(answer.name));
        row.insert("machineId".into(), json!(answer.machine));
        row.insert("machineReach".into(), json!(answer.reach));
    }
}

/// Whether a row of this computer's answer is a copy of a machine's task
/// (by its task's or its session's id).
pub(super) fn is_copy(row: &Value) -> bool {
    let lists = lists();
    let field = |name: &str| row.get(name).and_then(Value::as_str);
    field("workspaceId").is_some_and(|id| lists.machine_of_task(id).is_some())
        || field("sessionId").is_some_and(|id| lists.machine_of_session(id).is_some())
}

/// This computer's rows in `array` without the copies, then each machine's,
/// stamped.
pub(super) fn join_rows(
    mine: Vec<Value>,
    answers: &[Answer],
    rows_of: impl Fn(&Value) -> Vec<Value>,
    is_copy: impl Fn(&Value) -> bool,
) -> Vec<Value> {
    let mut rows: Vec<Value> = mine.into_iter().filter(|row| !is_copy(row)).collect();
    for answer in answers {
        for mut row in rows_of(&answer.value) {
            stamp(&mut row, answer);
            rows.push(row);
        }
    }
    rows
}

/// The array at `key` of an object (or the value itself, when it is one).
pub(super) fn array_at(value: &Value, key: Option<&str>) -> Vec<Value> {
    let found = match key {
        Some(key) => value.get(key),
        None => Some(value),
    };
    found.and_then(Value::as_array).cloned().unwrap_or_default()
}

/// `own=1`: this computer's own tasks only (a DCC this one is paired to
/// is asking).
#[derive(Debug, Default, Deserialize)]
pub(super) struct OwnQuery {
    own: Option<String>,
}

impl OwnQuery {
    pub(super) fn own(&self) -> bool {
        self.own.is_some()
    }
}

/// The home's state (`/api/v1/mobile/attention`) with each machine's.
pub(super) async fn join_attention(backend: &HttpBackend, mut value: Value) -> Value {
    let answers = ask_all(backend, "/api/v1/mobile/attention", DEADLINE).await;
    for key in ["items", "running", "requests"] {
        let joined = join_rows(
            array_at(&value, Some(key)),
            &answers,
            |answer| array_at(answer, Some(key)),
            is_copy,
        );
        value[key] = Value::Array(joined);
    }
    // Running: newest start first, wherever it runs.
    if let Some(running) = value.get_mut("running").and_then(Value::as_array_mut) {
        running.sort_by(|left, right| {
            let at = |row: &Value| row["startedAt"].as_str().unwrap_or_default().to_string();
            at(right).cmp(&at(left))
        });
    }
    value
}

/// The latest conversations (`/api/v1/sessions/search`) with each
/// machine's, newest first, `limit` in all.
pub(super) async fn join_sessions(backend: &HttpBackend, mine: Value, limit: usize) -> Value {
    let answers = ask_all(
        backend,
        &format!("/api/v1/sessions/search?limit={limit}"),
        DEADLINE,
    )
    .await;
    let mut rows = join_rows(
        array_at(&mine, None),
        &answers,
        |answer| array_at(answer, None),
        is_copy,
    );
    rows.sort_by(|left, right| {
        let at = |row: &Value| row["updatedAt"].as_str().unwrap_or_default().to_string();
        at(right).cmp(&at(left))
    });
    rows.truncate(limit);
    Value::Array(rows)
}

/// The tasks' worktrees (`/api/v1/combs`) with each machine's.
pub(super) async fn join_combs(backend: &HttpBackend, mine: Value) -> Value {
    let answers = ask_all(backend, "/api/v1/combs", DEADLINE).await;
    Value::Array(join_rows(
        array_at(&mine, None),
        &answers,
        |answer| array_at(answer, None),
        |row| {
            row["id"]
                .as_str()
                .is_some_and(|id| lists().machine_of_task(id).is_some())
        },
    ))
}

/// Each machine's own catalog (its agents, projects and tasks), for a new
/// task there; asked while this computer reads its own.
pub(super) async fn machine_catalogs(backend: &HttpBackend) -> Vec<Answer> {
    ask_all(backend, "/api/v1/mobile/catalog", CATALOG_DEADLINE).await
}

/// This computer's catalog with each machine's, its tasks without the copies.
pub(super) fn join_catalog(mut mine: Value, answers: &[Answer]) -> Value {
    let workspaces: Vec<Value> = array_at(&mine, Some("workspaces"))
        .into_iter()
        .filter(|workspace| {
            let id = workspace["id"].as_str().unwrap_or_default();
            let copied = workspace["rootPath"]
                .as_str()
                .is_some_and(|root| root.starts_with(crate::machine_mirror::MACHINE_PATH_SCHEME));
            !copied && lists().machine_of_task(id).is_none()
        })
        .collect();
    mine["workspaces"] = Value::Array(workspaces);
    mine["machines"] = Value::Array(
        answers
            .iter()
            .map(|answer| {
                json!({
                    "id": answer.machine,
                    "name": answer.name,
                    "reach": answer.reach,
                    "providers": answer.value["providers"],
                    "repositories": answer.value["repositories"],
                    "workspaces": answer.value["workspaces"],
                })
            })
            .collect(),
    );
    mine
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vps(value: Value, reach: Reach) -> Answer {
        Answer {
            machine: "m-1".into(),
            name: "VPS".into(),
            reach,
            value,
        }
    }

    #[test]
    fn a_machine_is_asked_for_its_own_tasks_only() {
        assert_eq!(own("/api/v1/combs"), "/api/v1/combs?own=1");
        assert_eq!(
            own("/api/v1/sessions/search?limit=60"),
            "/api/v1/sessions/search?limit=60&own=1"
        );
    }

    #[test]
    fn each_machines_rows_join_this_computers_stamped_without_the_copies() {
        let mine = vec![
            json!({"workspaceId": "here"}),
            json!({"workspaceId": "copied"}),
        ];
        let answers = [vps(
            json!({"items": [{"workspaceId": "copied"}, {"workspaceId": "there"}]}),
            Reach::Away,
        )];
        let rows = join_rows(
            mine,
            &answers,
            |value| array_at(value, Some("items")),
            |row| row["workspaceId"] == "copied",
        );
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0]["workspaceId"], "here");
        assert!(rows[0].get("machine").is_none());
        assert_eq!(rows[1]["workspaceId"], "copied");
        assert_eq!(rows[1]["machine"], "VPS");
        assert_eq!(rows[2]["machineId"], "m-1");
        assert_eq!(rows[2]["machineReach"], "away");
    }
}
