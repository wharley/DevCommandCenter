//! Where a task's conversation is read: this Mac's database, or the machine
//! that owns the task, which answers the same reading
//! (`dcc_server::task_conversation`) and pages its events
//! (`docs/PLANO_TAREFAS_NA_MAQUINA.md`, F2).

use std::path::{Path, PathBuf};

use dcc_core::domain::session::{SessionEventRecord, SessionId};
use dcc_server::room_facts::RoomFacts;
use dcc_server::task_conversation::TaskConversation;
use serde_json::Value;

use super::desktop_api::{DesktopApi, encode};
use super::machines::machine_path;
use super::task_place::TaskPlace;

/// Events asked of a machine per page (its server's most is 2000).
const MACHINE_PAGE: usize = 1_000;

/// How far back a machine's last turn is looked for.
const LAST_TURN: u64 = 2_000;

/// One GET on the machine's API.
pub(crate) type Ask = Box<dyn Fn(&str) -> anyhow::Result<Value> + Send + Sync>;

pub(crate) enum Source {
    Here(PathBuf),
    Machine { machine: String, ask: Ask },
}

/// Events after the cursor; `reset` when the history went back and the
/// cursor holds no more (they are then the whole history).
pub(crate) struct Fresh {
    pub events: Vec<SessionEventRecord>,
    pub reset: bool,
}

impl Source {
    /// The task's source, by where the task list says it lives.
    pub(crate) fn of(db_path: &Path, task: &str) -> Self {
        Self::on(db_path, TaskPlace::machine_of_task(task))
    }

    /// A conversation's source, known by its own id.
    pub(crate) fn of_session(db_path: &Path, session: &str) -> Self {
        Self::on(db_path, TaskPlace::machine_of_session(session))
    }

    fn on(db_path: &Path, machine: Option<String>) -> Self {
        let api = machine.and_then(|machine| {
            // Tests never reach this computer's running DCC.
            let api = (!cfg!(test)).then(DesktopApi::load).flatten()?;
            Some((api.on_machine(&machine), machine))
        });
        match api {
            Some((api, machine)) => Self::Machine {
                machine,
                ask: Box::new(move |path| {
                    api.get(path).map_err(|error| anyhow::anyhow!("{error}"))
                }),
            },
            None => Self::Here(db_path.to_path_buf()),
        }
    }

    /// The machine it reads from; none for this Mac.
    pub(crate) fn machine(&self) -> Option<&str> {
        match self {
            Self::Here(_) => None,
            Self::Machine { machine, .. } => Some(machine),
        }
    }

    /// Everything the conversation reads besides its events. A machine's
    /// folders come marked with the machine (`TaskPlace::of`).
    pub(crate) fn read(
        &self,
        task: &str,
        wanted: Option<&str>,
    ) -> anyhow::Result<TaskConversation> {
        match self {
            Self::Here(db_path) => dcc_server::task_conversation::read(db_path, task, wanted)
                .map_err(anyhow::Error::msg),
            Self::Machine { machine, ask } => {
                let mut path = format!("/api/v1/tasks/{}/conversation", encode(task));
                if let Some(wanted) = wanted {
                    path.push_str(&format!("?session={}", encode(wanted)));
                }
                let mut read: TaskConversation = serde_json::from_value(ask(&path)?)?;
                mark(&mut read, machine);
                Ok(read)
            }
        }
    }

    /// When the session last showed a sign of life.
    pub(crate) fn last_event_at(&self, session: &str) -> Option<String> {
        match self {
            Self::Here(db_path) => dcc_infra::db::SqliteSessionRepo::open_read_only(db_path)
                .ok()?
                .last_event_at_sync(&SessionId(session.to_string()))
                .ok()?,
            Self::Machine { ask, .. } => {
                // A page past the end says where the end is.
                let path = format!("/api/v1/sessions/{}/events", encode(session));
                let end = ask(&format!("{path}?after={}&limit=1", u32::MAX)).ok()?;
                let last = end.get("lastSeq")?.as_u64()?.checked_sub(1)?;
                let page = ask(&format!("{path}?after={last}&limit=1")).ok()?;
                let at = page.pointer("/events/0/occurredAt")?.as_str()?;
                Some(at.to_string())
            }
        }
    }

    /// The events of its last turn. A machine's are looked for among its
    /// latest ones, never the whole history.
    pub(crate) fn last_turn(&self, session: &str) -> anyhow::Result<Vec<SessionEventRecord>> {
        match self {
            Self::Here(db_path) => Ok(dcc_infra::db::SqliteSessionRepo::open_read_only(db_path)?
                .last_turn_events_sync(&SessionId(session.to_string()))?),
            Self::Machine { ask, .. } => {
                let end = ask(&format!(
                    "/api/v1/sessions/{}/events?after={}&limit=1",
                    encode(session),
                    u32::MAX
                ))?;
                let last = end.get("lastSeq").and_then(Value::as_u64).unwrap_or(0);
                let after = last.saturating_sub(LAST_TURN);
                Ok(machine_events(ask, session, after)?.events)
            }
        }
    }

    /// What an agent's conversation shows besides its events.
    pub(crate) fn room_facts(&self, session: &str) -> anyhow::Result<RoomFacts> {
        match self {
            Self::Here(db_path) => {
                let sessions = dcc_infra::db::SqliteSessionRepo::open_read_only(db_path)?;
                dcc_server::room_facts::read(&sessions, session).map_err(anyhow::Error::msg)
            }
            Self::Machine { ask, .. } => Ok(serde_json::from_value(ask(&format!(
                "/api/v1/sessions/{}/room-facts",
                encode(session)
            ))?)?),
        }
    }

    /// The session's events after `after`, every page of them.
    pub(crate) fn events_after(&self, session: &str, after: u64) -> anyhow::Result<Fresh> {
        match self {
            Self::Here(db_path) => Ok(Fresh {
                events: super::conversation::session_events_after(db_path, session, after)?,
                reset: false,
            }),
            Self::Machine { ask, .. } => machine_events(ask, session, after),
        }
    }
}

/// `/sessions/:id/events?after=` page by page. A cursor the machine can no
/// longer continue (`reset`, or its history now ends before the cursor)
/// reads the whole history again.
fn machine_events(ask: &Ask, session: &str, after: u64) -> anyhow::Result<Fresh> {
    let mut cursor = after;
    let mut events = Vec::new();
    let mut reset = false;
    loop {
        let page = ask(&format!(
            "/api/v1/sessions/{}/events?after={cursor}&limit={MACHINE_PAGE}",
            encode(session)
        ))?;
        let last = page.get("lastSeq").and_then(Value::as_u64).unwrap_or(0);
        let gone_back = page.get("reset").and_then(Value::as_bool) == Some(true) || last < cursor;
        if gone_back && !reset {
            reset = true;
            cursor = 0;
            events.clear();
            continue;
        }
        let batch: Vec<SessionEventRecord> =
            serde_json::from_value(page.get("events").cloned().unwrap_or(Value::Null))
                .unwrap_or_default();
        if let Some(event) = batch.last() {
            cursor = event.sequence;
        }
        let more = page.get("hasMore").and_then(Value::as_bool) == Some(true) && !batch.is_empty();
        events.extend(batch);
        if !more {
            return Ok(Fresh { events, reset });
        }
    }
}

/// The machine's folders, marked with the machine.
fn mark(read: &mut TaskConversation, machine: &str) {
    let here = |path: &mut String| *path = machine_path(machine, path);
    if let Some(workspace) = read.workspace.as_mut() {
        here(&mut workspace.root_path);
        if let Some(worktree) = workspace.worktree_path.as_mut() {
            here(worktree);
        }
    }
    if let Some(repository) = read.repository.as_mut() {
        here(&mut repository.root_path);
    }
    for summary in read
        .summaries
        .iter_mut()
        .chain(read.new_task_children.iter_mut())
    {
        if let Some(folder) = summary.session.working_directory_override.as_mut() {
            here(folder);
        }
    }
}

#[cfg(test)]
#[path = "conversation_source_tests.rs"]
mod tests;
