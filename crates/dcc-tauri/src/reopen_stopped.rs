//! "Parar" closes a conversation (`SessionState::Aborted`), and a closed one
//! takes no turn. An agent has a single conversation, so whatever comes to it
//! next (a message, a routine, a colleague's request) opens it again. The
//! answer a colleague brings back does not: the person stopped who asked.

use dcc_core::application::{resume_session, ResumeSessionInput};
use dcc_core::domain::session::{SessionId, SessionState};

use crate::state::SessionCommandState;

/// Opens `session_id` again when a stop closed it; the turn that follows
/// attaches the provider.
pub async fn reopen_stopped(state: &SessionCommandState, session_id: &str) -> Result<(), String> {
    let id = SessionId(session_id.to_string());
    let found = state
        .peek_session(&id)
        .await
        .map_err(|error| error.to_string())?;
    let Some(session) = found.filter(|session| session.state == SessionState::Aborted) else {
        return Ok(());
    };
    let _transition = state
        .acquire_provider_transition(&session.id)
        .await
        .map_err(|error| error.to_string())?;
    let input = ResumeSessionInput {
        session_id: session.id.clone(),
    };
    resume_session(state, state, state, input)
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::project::ProjectId;
    use dcc_core::domain::session::{Session, SessionEventKind, SessionEventRecord};
    use dcc_core::domain::workspace::WorkspaceId;
    use dcc_core::ports::{SessionEventRepo, SessionRepo};

    #[tokio::test]
    async fn a_stopped_conversation_takes_the_next_message() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let state = SessionCommandState::new_headless(root.join("s.sqlite"), root.join("data"));
        let mut session = Session {
            id: SessionId("s".into()),
            project_id: ProjectId("dcc-agent-dcc-guide".into()),
            workspace_id: WorkspaceId("home".into()),
            additional_workspace_ids: Vec::new(),
            provider_id: "codex".into(),
            model: None,
            provider_runtime: None,
            working_directory_override: None,
            state: SessionState::Active,
            created_at: "2026-12-27T15:00:00Z".into(),
            updated_at: "2026-12-27T15:00:00Z".into(),
        };
        let kinds = [
            SessionEventKind::SessionStarted {
                workspace_id: session.workspace_id.clone(),
                project_id: session.project_id.clone(),
                provider_id: "codex".into(),
                model: None,
                forked_from: None,
            },
            SessionEventKind::SessionAborted { reason: None },
        ];
        session.state = SessionState::Aborted;
        state.save_session(&session).await.unwrap();
        for (index, kind) in kinds.into_iter().enumerate() {
            let event = SessionEventRecord {
                event_id: format!("e{index}"),
                session_id: session.id.clone(),
                sequence: index as u64 + 1,
                occurred_at: "2026-12-27T15:00:00Z".into(),
                kind,
            };
            state.append_event(&event).await.unwrap();
        }
        reopen_stopped(&state, "s").await.unwrap();
        let open = state.peek_session(&session.id).await.unwrap().unwrap();
        assert_eq!(open.state, SessionState::Active);
        // Open already: nothing is written.
        reopen_stopped(&state, "s").await.unwrap();
        let events = state.list_events_by_session(&session.id).await.unwrap();
        assert_eq!(events.len(), 3);
    }
}
