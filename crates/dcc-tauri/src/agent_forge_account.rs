//! Which code account each running agent was started with
//! (`dcc_infra::forge::agent_account`). A process keeps the environment it
//! started with, so when the project's account changes, or a second one
//! signs in, the agent starts again at its next turn, resuming its own
//! conversation.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, OnceLock};

use dcc_core::domain::session::{Session, SessionId, SessionProjection};
use dcc_core::domain::workspace::WorkspaceId;
use dcc_core::ports::{SessionEventRepo, WorkspaceRepo};
use dcc_core::Result;
use dcc_infra::db::SqliteWorkspaceRepo;
use dcc_infra::forge::agent_account::{self, AgentAccount};

use crate::state::{ProviderTransitionGuard, SessionCommandState};

fn started_with() -> MutexGuard<'static, HashMap<SessionId, Option<AgentAccount>>> {
    static STARTED: OnceLock<Mutex<HashMap<SessionId, Option<AgentAccount>>>> = OnceLock::new();
    STARTED
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A session whose start was not seen has nothing to compare.
fn changed(started: Option<&Option<AgentAccount>>, now: &Option<AgentAccount>) -> bool {
    started.is_some_and(|started| started != now)
}

async fn account_of(db_path: &Path, workspace_id: &WorkspaceId) -> Option<AgentAccount> {
    let repo = SqliteWorkspaceRepo::open(db_path).ok()?;
    let workspace = repo.get_workspace(workspace_id).await.ok()??;
    crate::rt::spawn_blocking(move || agent_account::for_task(&repo, &workspace))
        .await
        .ok()?
}

/// The variables of the task's account, remembered as this session's.
pub(crate) async fn env_for_start(
    db_path: &Path,
    session_id: &SessionId,
    workspace_id: &WorkspaceId,
) -> Vec<(String, String)> {
    let account = account_of(db_path, workspace_id).await;
    let env = match account.clone() {
        Some(account) => crate::rt::spawn_blocking(move || account.env())
            .await
            .unwrap_or_default(),
        None => Vec::new(),
    };
    if account.is_some() && env.is_empty() {
        // The token was not read: nothing to compare the next turn with.
        started_with().remove(session_id);
    } else {
        started_with().insert(session_id.clone(), account);
    }
    env
}

impl SessionCommandState {
    /// Before a turn: an idle agent started with another account is let go,
    /// and the turn starts it again. A running turn is never touched.
    pub(crate) async fn drop_binding_of_another_forge_account(
        &self,
        transition: &ProviderTransitionGuard,
        session: &Session,
    ) -> Result<()> {
        if !started_with().contains_key(&session.id) {
            return Ok(());
        }
        let now = account_of(&self.db_path, &session.workspace_id).await;
        if !changed(started_with().get(&session.id), &now) {
            return Ok(());
        }
        let history = SessionEventRepo::list_events_by_session(self, &session.id).await?;
        let busy = SessionProjection::fold(&history)
            .and_then(|projection| projection.active_turn_id)
            .is_some();
        if busy {
            return Ok(());
        }
        self.cancel_provider_session_if_attached_under_transition(transition, &session.id)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(login: &str) -> Option<AgentAccount> {
        Some(AgentAccount {
            host: "github.com".into(),
            login: login.into(),
        })
    }

    #[test]
    fn only_another_account_starts_the_agent_again() {
        assert!(!changed(None, &account("ana")));
        assert!(!changed(Some(&account("ana")), &account("ana")));
        assert!(!changed(Some(&None), &None));
        assert!(changed(Some(&account("ana")), &account("bia")));
        // A second account signed in, or one left alone.
        assert!(changed(Some(&None), &account("ana")));
        assert!(changed(Some(&account("ana")), &None));
    }
}
