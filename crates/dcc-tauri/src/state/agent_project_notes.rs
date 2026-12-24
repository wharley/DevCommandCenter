//! The project notes for an agent's turn (`dcc_core::domain::project_notes`):
//! the tasks agents work in, read from DCC's records with no model. In its
//! own conversation, the projects it works in (every one for the
//! Coordinator, or an agent placed in none); in a task, that task's project.

use chrono::Utc;
use dcc_core::domain::agent_conversation::home_agent_id;
use dcc_core::domain::project_notes::{project_notes_block, NoteState, NoteTask};

use super::*;

impl SessionCommandState {
    pub(super) fn project_notes(
        &self,
        session_id: &SessionId,
        agent_id: &str,
        task_project: Option<&str>,
    ) -> Result<Option<String>> {
        let agents = self
            .session_repo
            .list_stored_resident_agents(&Default::default())?;
        let me = agents.iter().find(|agent| agent.id == agent_id);
        let scope: Option<Vec<String>> = match task_project {
            Some(project) => Some(vec![project.to_string()]),
            None => me
                .filter(|agent| {
                    !dcc_core::domain::agent_guide::is_coordinator(agent) && !agent.projects.is_empty()
                })
                .map(|agent| agent.projects.clone()),
        };
        let names = self.session_repo.project_display_names().unwrap_or_default();
        let mut tasks = Vec::new();
        for binding in self.list_agent_session_bindings()? {
            if binding.session_id == session_id.0 || home_agent_id(&binding.project_id).is_some() {
                continue;
            }
            let Some(row) = self.session_repo.task_note_row(&binding.workspace_id) else {
                continue;
            };
            if scope
                .as_ref()
                .is_some_and(|scope| !scope.contains(&row.project_id))
            {
                continue;
            }
            let id = SessionId(binding.session_id.clone());
            let ended = self.session_repo.last_turn_end(&id)?;
            let state = match row.state.as_str() {
                "completed" => NoteState::Done,
                "archived" => NoteState::Archived,
                _ if self.turn_runs(&id)? => NoteState::Working,
                _ => NoteState::Open,
            };
            tasks.push(NoteTask {
                project: names
                    .get(&row.project_id)
                    .cloned()
                    .unwrap_or_else(|| row.project_id.clone()),
                task: if row.name.trim().is_empty() {
                    binding.title.clone().unwrap_or_else(|| "a task".to_string())
                } else {
                    row.name.clone()
                },
                agent: agents
                    .iter()
                    .find(|agent| agent.id == binding.agent_id)
                    .map_or_else(|| binding.agent_id.clone(), |agent| agent.name.clone()),
                state,
                branch: row.branch.clone(),
                at: ended.unwrap_or(row.updated_at),
            });
        }
        Ok(project_notes_block(tasks, Utc::now()))
    }

    /// Whether a turn of `session_id` runs now.
    fn turn_runs(&self, session_id: &SessionId) -> Result<bool> {
        let events = self.session_repo.list_events_by_session_sync(session_id)?;
        Ok(dcc_core::domain::session::SessionProjection::fold(&events)
            .and_then(|projection| projection.active_turn_id)
            .is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use dcc_core::domain::agent::{ResidentAgentDraft, ReviewerPresetText};
    use dcc_core::domain::agent_conversation::home_project_id;
    use dcc_core::domain::project::ProjectId;
    use dcc_core::domain::session::{Session, SessionEventKind, SessionEventRecord, SessionState};
    use dcc_core::domain::workspace::{Workspace, WorkspaceId, WorkspaceState};
    use dcc_core::ports::{SessionEventRepo, SessionRepo, WorkspaceRepo};
    use serde_json::json;

    fn session(id: &str, project: &str) -> Session {
        Session {
            id: SessionId(id.to_string()),
            project_id: ProjectId(project.to_string()),
            workspace_id: WorkspaceId(format!("w-{id}")),
            additional_workspace_ids: Vec::new(),
            provider_id: "claude_code".to_string(),
            model: None,
            provider_runtime: None,
            working_directory_override: None,
            state: SessionState::Active,
            created_at: "2026-12-15T10:00:00Z".to_string(),
            updated_at: "2026-12-15T10:00:00Z".to_string(),
        }
    }

    async fn task(state: &SessionCommandState, id: &str, project: &str, name: &str, at: WorkspaceState) {
        let now = Utc::now().to_rfc3339();
        dcc_infra::db::SqliteWorkspaceRepo::open(state.db_path())
            .unwrap()
            .save_workspace(&Workspace {
                id: WorkspaceId(format!("w-{id}")),
                project_id: ProjectId(project.into()),
                name: Some(name.into()),
                root_path: "/r".into(),
                base_branch: "main".into(),
                worktree_path: None,
                source: None,
                state: at,
                setup_report: None,
                pinned_at: None,
                snoozed_until: None,
                reopened_at: None,
                created_at: now.clone(),
                updated_at: now,
            })
            .await
            .unwrap();
    }

    async fn event(state: &SessionCommandState, session: &str, sequence: u64, kind: serde_json::Value) {
        SessionEventRepo::append_event(
            state,
            &SessionEventRecord {
                event_id: format!("{session}-{sequence}"),
                session_id: SessionId(session.to_string()),
                sequence,
                occurred_at: (Utc::now() - Duration::minutes(10 - sequence as i64)).to_rfc3339(),
                kind: serde_json::from_value::<SessionEventKind>(kind).unwrap(),
            },
        )
        .await
        .unwrap();
    }

    #[tokio::test(flavor = "current_thread")]
    async fn an_agent_hears_what_the_team_does_in_its_projects() {
        let root = tempfile::tempdir().unwrap();
        let physical = std::fs::canonicalize(root.path()).unwrap();
        let state = SessionCommandState::new_headless(physical.join("state.sqlite"), physical.join("app-data"));
        let mut draft = ResidentAgentDraft::reviewer(&ReviewerPresetText::default());
        draft.name = "Backend".into();
        let backend = state.save_resident_agent(None, draft).unwrap();
        let home = session("home", &home_project_id(&backend.id));
        let cupom = session("cupom", "checkout");
        let banner = session("banner", "site");
        task(&state, "cupom", "checkout", "Cupom na API", WorkspaceState::Ready).await;
        task(&state, "banner", "site", "Banner", WorkspaceState::Completed).await;
        for each in [&home, &cupom, &banner] {
            SessionRepo::save_session(&state, each).await.unwrap();
            state.bind_session_agent(&each.id, &backend.id).unwrap();
        }
        // The Cupom task has a turn running.
        event(&state, "cupom", 1, json!({ "type": "turn_started", "turnId": "t1", "prompt": "faça" })).await;
        let notes = state.project_notes(&home.id, &backend.id, None).unwrap().unwrap();
        assert!(notes.contains("Backend — \"Cupom na API\" (working now"), "{notes}");
        assert!(notes.contains("\"Banner\" (done"), "{notes}");
        // In a task, only its project, and not itself.
        let in_task = state.project_notes(&banner.id, &backend.id, Some("checkout")).unwrap().unwrap();
        assert!(in_task.contains("Cupom na API"));
        assert!(!in_task.contains("Banner"));
        assert!(state.project_notes(&cupom.id, &backend.id, Some("checkout")).unwrap().is_none());
    }
}
