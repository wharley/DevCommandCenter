//! "Transformar em projeto": a conversation without a project
//! (`dcc_core::domain::no_project`) becomes one of the person's. The folder
//! stays where it is, since the agent's own conversation is bound to the path
//! (T3 Code's `promote`); only its project stops being a hidden one.

use dcc_core::application::linked_task::infer_project_id_from_workspace_root;
use dcc_core::domain::no_project::{is_conversation, is_conversation_root};
use dcc_core::domain::repository::Repository;
use dcc_core::ports::{RepositoryRepo, WorkspaceRepo};
use dcc_infra::db::SqliteWorkspaceRepo;
use dcc_infra::workspace_deletion::conversation::CONVERSATION_BUSY;

use super::*;

const MAX_NAME: usize = 80;

fn invalid(message: &str) -> dcc_core::CoreError {
    dcc_core::CoreError::InvalidInput(message.to_string())
}

/// One line, without the spaces around and between that nobody sees.
fn project_name(name: &str) -> Option<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = name.chars().take(MAX_NAME).collect();
    let name = name.trim_end();
    (!name.is_empty()).then(|| name.to_string())
}

impl SessionCommandState {
    /// Answers the project it is now. Asked again of one that already became
    /// a project, answers that one.
    pub async fn make_conversation_a_project(
        &self,
        home: &Path,
        task: &WorkspaceId,
        name: &str,
    ) -> Result<Repository> {
        let repo = SqliteWorkspaceRepo::open(self.db_path())?;
        let workspace = repo
            .get_workspace(task)
            .await?
            .filter(|workspace| is_conversation_root(home, Path::new(workspace.root_path.trim())))
            .ok_or_else(|| invalid("the task is not a conversation without a project"))?;
        let root = workspace.root_path.trim();
        let hidden = workspace.project_id.0.clone();
        if is_conversation(&hidden) {
            let name = project_name(name).ok_or_else(|| invalid("the project needs a name"))?;
            // No turn starts in it from here on: each waits for its session's
            // lock and then reads the session again, already of the project.
            let sessions = self.list_workspace_sessions(task)?;
            let mut held = Vec::new();
            for summary in &sessions {
                let id = &summary.session.id;
                held.push((id, self.acquire_provider_transition(id).await?));
            }
            let active = self.active_turns().await?;
            if held
                .iter()
                .any(|(id, _)| active.iter().any(|(working, _)| *working == id.0))
            {
                return Err(invalid(CONVERSATION_BUSY));
            }
            repo.make_persons_project(&hidden, &infer_project_id_from_workspace_root(root), &name)?;
            // The next request starts the agent again, in the same
            // conversation, with what a project gives it.
            for (id, transition) in &held {
                if let Err(error) = self
                    .cancel_provider_session_if_attached_under_transition(transition, id)
                    .await
                {
                    eprintln!("[DCC] agent of a new project not restarted: {error}");
                }
            }
            drop(held);
            self.say_it_became_a_project(task, &sessions, &name).await;
        }
        repo.list_repositories()
            .await?
            .into_iter()
            .find(|repository| repository.root_path.trim() == root)
            .ok_or_else(|| invalid("the conversation has no project record"))
    }

    /// A line in the conversation used last. It is a project all the same
    /// when the line cannot be written.
    async fn say_it_became_a_project(
        &self,
        task: &WorkspaceId,
        sessions: &[WorkspaceSessionSummary],
        name: &str,
    ) {
        let aside = self.side_question_ids(&task.0).unwrap_or_default();
        let Some(latest) = sessions
            .iter()
            .map(|summary| &summary.session)
            .filter(|session| !aside.contains(&session.id.0))
            .max_by(|a, b| a.updated_at.cmp(&b.updated_at))
        else {
            return;
        };
        if let Err(error) =
            dcc_core::application::record_became_project(self, self, &latest.id, name).await
        {
            eprintln!("[DCC] new project not said in the conversation: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_one_line_and_never_empty() {
        assert_eq!(
            project_name("  controle \n de  clientes "),
            Some("controle de clientes".into())
        );
        assert_eq!(project_name(" \t "), None);
        assert_eq!(project_name(&"é".repeat(200)).unwrap().chars().count(), 80);
    }

    #[tokio::test]
    async fn with_an_agent_at_work_nothing_changes() {
        use crate::state::tests::{
            inert_provider_binding, sample_session, sample_workspace, save_active_session_thread,
        };
        let home = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(home.path()).unwrap();
        let state = SessionCommandState::new_headless(home.join("dcc.sqlite"), home.join("app"));
        let hidden = ProjectId("dcc-conversation-c".into());
        let mut session = sample_session("busy");
        session.project_id = hidden.clone();
        let mut workspace = sample_workspace(&session.workspace_id.0, "");
        workspace.project_id = hidden.clone();
        workspace.worktree_path = None;
        workspace.root_path = home
            .join(".dcc/conversas/2027-01-01-x-1")
            .to_string_lossy()
            .into_owned();
        let repo = SqliteWorkspaceRepo::open(state.db_path()).unwrap();
        repo.save_workspace(&workspace).await.unwrap();
        SessionRepo::save_session(&state, &session).await.unwrap();
        save_active_session_thread(&state, &session).await;
        let binding = inert_provider_binding(&session.id);
        *binding.current_turn_id.lock().await = Some("turn-1".into());
        state
            .store
            .lock()
            .unwrap()
            .provider_sessions
            .insert(session.id.clone(), binding);

        let refused = state
            .make_conversation_a_project(&home, &workspace.id, "Clientes")
            .await
            .unwrap_err();
        assert!(refused.to_string().contains(CONVERSATION_BUSY));
        let kept = repo.get_workspace(&workspace.id).await.unwrap().unwrap();
        assert_eq!(kept.project_id, hidden);
    }
}
