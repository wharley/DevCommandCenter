use std::path::{Path, PathBuf};

use dcc_core::domain::project::ProjectId;
use dcc_core::domain::session::{
    Session, SessionEventKind, SessionEventRecord, SessionId, SessionState, TurnId,
};
use dcc_core::domain::thread::{Thread, ThreadId};
use dcc_core::domain::workspace::{Workspace, WorkspaceId, WorkspaceState};
use dcc_core::ports::{SessionEventRepo, SessionRepo, ThreadRepo, WorkspaceRepo};
use dcc_infra::db::{SqliteSessionRepo, SqliteWorkspaceRepo};
use futures::executor::block_on;
use serde_json::json;

use super::{Ask, Source};
use crate::data::conversation::{EventCache, load_from};
use crate::data::task_place::TaskPlace;

/// A machine's own database: a task in a worktree there, one conversation
/// with `prompts` turns.
fn machine_db(prompts: usize) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("database.sqlite");
    let workspaces = SqliteWorkspaceRepo::open(&db).unwrap();
    block_on(workspaces.save_workspace(&Workspace {
        id: WorkspaceId("t-1".into()),
        project_id: ProjectId("p-1".into()),
        name: Some("Parser".into()),
        root_path: "/home/dcc/repo".into(),
        base_branch: "main".into(),
        worktree_path: Some("/home/dcc/wt".into()),
        source: None,
        state: WorkspaceState::Ready,
        setup_report: None,
        pinned_at: None,
        snoozed_until: None,
        reopened_at: None,
        created_at: "2026-12-17T00:00:00Z".into(),
        updated_at: "2026-12-17T00:00:00Z".into(),
    }))
    .unwrap();
    let sessions = SqliteSessionRepo::open(&db).unwrap();
    block_on(sessions.save_session(&Session {
        id: SessionId("s-1".into()),
        project_id: ProjectId("p-1".into()),
        workspace_id: WorkspaceId("t-1".into()),
        additional_workspace_ids: Vec::new(),
        provider_id: "codex".into(),
        model: None,
        provider_runtime: None,
        working_directory_override: None,
        state: SessionState::Active,
        created_at: "2026-12-17T00:00:00Z".into(),
        updated_at: "2026-12-17T00:00:00Z".into(),
    }))
    .unwrap();
    block_on(sessions.save_thread(&Thread {
        id: ThreadId("th-1".into()),
        project_id: ProjectId("p-1".into()),
        session_id: Some(SessionId("s-1".into())),
        title: "Parser".into(),
        archived_at: None,
    }))
    .unwrap();
    for turn in 0..prompts {
        block_on(sessions.append_event(&SessionEventRecord {
            event_id: format!("e-{turn}"),
            session_id: SessionId("s-1".into()),
            sequence: 0,
            occurred_at: "2026-12-17T00:00:01Z".into(),
            kind: SessionEventKind::TurnStarted {
                turn_id: TurnId(format!("turn-{turn}")),
                prompt: format!("Pedido {turn}"),
                plan_mode: None,
                model: None,
                evidence: None,
                retry_of_turn_id: None,
                approval_policy: None,
            },
        }))
        .unwrap();
    }
    (dir, db)
}

/// The machine's server as this app asks it: the conversation's reading
/// and its events by page, from the machine's own database.
fn machine(db: &Path) -> Source {
    let db = db.to_path_buf();
    let ask: Ask = Box::new(move |path| {
        if let Some(rest) = path.strip_prefix("/api/v1/tasks/t-1/conversation") {
            let wanted = rest.strip_prefix("?session=");
            let read = dcc_server::task_conversation::read(&db, "t-1", wanted)
                .map_err(anyhow::Error::msg)?;
            return Ok(serde_json::to_value(read)?);
        }
        let query = path
            .strip_prefix("/api/v1/sessions/s-1/events?")
            .ok_or_else(|| anyhow::anyhow!("not asked here: {path}"))?;
        let number = |key: &str| -> u64 {
            query
                .split('&')
                .find_map(|pair| pair.strip_prefix(key)?.parse().ok())
                .unwrap()
        };
        let (after, limit) = (number("after="), number("limit=") as usize);
        let sessions = SqliteSessionRepo::open_read_only(&db)?;
        let id = SessionId("s-1".into());
        let mut events = sessions.list_events_by_session_after_sync(&id, after, limit + 1)?;
        let more = events.len() > limit;
        events.truncate(limit);
        let last = sessions.last_event_sequence_sync(&id)?;
        Ok(json!({ "events": events, "lastSeq": last, "hasMore": more }))
    });
    Source::Machine {
        machine: "m-1".into(),
        ask,
    }
}

fn prompts(rows: &[dcc_core::domain::timeline::TimelineMessage]) -> usize {
    rows.iter()
        .filter(|row| row.role == dcc_core::domain::timeline::Role::User)
        .count()
}

#[test]
fn a_machines_conversation_comes_from_the_machine_with_nothing_here() {
    let (_dir, db) = machine_db(3);
    let source = machine(&db);
    let mut cache = EventCache::default();
    let conversation = load_from(&source, "t-1", None, &mut cache).unwrap();

    assert_eq!(conversation.session_id.as_deref(), Some("s-1"));
    assert_eq!(conversation.last_sequence, 3);
    assert_eq!(prompts(&conversation.rows), 3);
    assert_eq!(conversation.workspace_name.as_deref(), Some("Parser"));
    // The other screens still find the machine by the task's folders.
    let place = TaskPlace::of(conversation.workspace_path.as_deref().unwrap(), None).unwrap();
    assert_eq!(place.machine.as_deref(), Some("m-1"));
    assert_eq!(place.root, "/home/dcc/wt");
    assert_eq!(
        TaskPlace::machine_of(conversation.root_path.as_deref().unwrap()).as_deref(),
        Some("m-1")
    );
    let start = conversation.new_thread.unwrap();
    assert_eq!(
        (start.workspace_id.as_str(), start.project_id.as_str()),
        ("t-1", "p-1")
    );
}

#[test]
fn the_next_reading_asks_the_machine_only_for_what_is_new() {
    let (_dir, db) = machine_db(2);
    let source = machine(&db);
    let mut cache = EventCache::default();
    load_from(&source, "t-1", None, &mut cache).unwrap();
    let sessions = SqliteSessionRepo::open(&db).unwrap();
    block_on(sessions.append_event(&SessionEventRecord {
        event_id: "e-new".into(),
        session_id: SessionId("s-1".into()),
        sequence: 0,
        occurred_at: "2026-12-17T00:00:02Z".into(),
        kind: SessionEventKind::SessionResumed,
    }))
    .unwrap();
    let conversation = load_from(&source, "t-1", None, &mut cache).unwrap();
    assert_eq!(conversation.last_sequence, 3);
    assert_eq!(prompts(&conversation.rows), 2);
}

#[test]
fn a_history_the_machine_no_longer_has_is_read_again_whole() {
    let (_dir, db) = machine_db(2);
    let source = machine(&db);
    // What was read before, from a longer history (a copy, another run).
    let fresh = source.events_after("s-1", 9).unwrap();
    assert!(fresh.reset);
    assert_eq!(fresh.events.len(), 2);
}

#[test]
fn a_task_this_mac_has_no_record_of_reads_nothing_here() {
    let source = Source::Here(PathBuf::from("/nowhere/database.sqlite"));
    let mut cache = EventCache::default();
    let conversation = load_from(&source, "t-1", None, &mut cache).unwrap();
    assert_eq!(conversation.session_id, None);
    assert!(conversation.rows.is_empty());
}
