//! Children that edit at the same time, each in a worktree of its own
//! (`isolation: "worktree"`). When one finishes, DCC merges its edits into
//! the parent's checkout by itself, so the parent hears back with them
//! already there, like a child that shares the checkout. Edits that do not
//! merge stay in the child's worktree, waiting for the person.

use dcc_core::domain::delegation::{Delegation, DelegationKind, DelegationMode, DelegationOrigin};
use dcc_core::ports::DelegationWorktreeOperationRepo;
use dcc_infra::delegation_apply::NOTHING_TO_APPLY;
use tokio::sync::Mutex;

use crate::commands::delegation_commands::settle_reviewed_delegation;
use crate::commands::workspace_commands::{
    workspace_apply_delegation_worktree_with_state, WorkspaceApplyDelegationWorktreeInput,
};
use crate::state::{SessionCommandState, WorkspaceCommandState};

/// One merge at a time: a merge reads the checkout, then writes it, and a
/// sibling landing in between would make it refuse.
static MERGING: Mutex<()> = Mutex::const_new(());

/// Whether DCC merges this child's worktree on its own. The person's own
/// delegations (a plan, a re-run on several providers) are alternatives to
/// choose from and keep their review.
pub fn merges_itself(delegation: &Delegation) -> bool {
    delegation.origin == DelegationOrigin::Agent
        && delegation.kind == DelegationKind::Delegation
        && matches!(delegation.mode, DelegationMode::Implement)
        && !delegation.budget.shared_checkout
        && delegation.budget.new_task.is_none()
}

pub(crate) enum MergeOutcome {
    /// The edits are in the parent's checkout.
    Merged(Delegation),
    /// The child changed no file.
    Nothing(Delegation),
    /// Nothing was written; the worktree at `path` waits for the person.
    Held { reason: String, path: String },
}

pub(crate) async fn merge_into_parent(
    state: &SessionCommandState,
    delegation: &Delegation,
) -> MergeOutcome {
    let _one = MERGING.lock().await;
    let operation =
        DelegationWorktreeOperationRepo::get_delegation_worktree_operation_by_delegation_id(
            state,
            &delegation.id,
        )
        .await;
    let (root, path) = match operation {
        Ok(Some(operation)) => (operation.source_root, operation.worktree_path),
        Ok(None) => return held("its worktree is not on record", ""),
        Err(error) => return held(&error.to_string(), ""),
    };
    let applied = workspace_apply_delegation_worktree_with_state(
        &WorkspaceCommandState::from_session(state),
        WorkspaceApplyDelegationWorktreeInput {
            workspace_root: root,
            delegation_id: delegation.id.clone(),
            merge: true,
        },
    )
    .await;
    let nothing = match applied {
        Ok(_) => false,
        Err(error) if error == NOTHING_TO_APPLY => true,
        Err(error) => return held(&error, &path),
    };
    match settle_reviewed_delegation(state, delegation.clone(), None).await {
        Ok(settled) if nothing => MergeOutcome::Nothing(settled),
        Ok(settled) => MergeOutcome::Merged(settled),
        Err(error) => held(&error, &path),
    }
}

fn held(reason: &str, path: &str) -> MergeOutcome {
    MergeOutcome::Held {
        reason: reason.to_string(),
        path: path.to_string(),
    }
}

/// What the parent reads under the result about where the edits are.
pub(crate) fn outcome_note(outcome: &MergeOutcome) -> String {
    match outcome {
        MergeOutcome::Merged(_) => "DCC merged these edits into your workspace, uncommitted — do not redo them. Run the checks there: the child ran its own without your other changes.".to_string(),
        MergeOutcome::Nothing(_) => "It changed no files.".to_string(),
        MergeOutcome::Held { reason, path } => {
            let mut note = format!("DCC tried to merge these edits into your workspace and wrote nothing: {reason}.");
            if !path.is_empty() {
                note.push_str(&format!(" The child's version is at {path}. Tell the human; if they ask you to reconcile the two, read it there and make the changes in your workspace, then they discard the card."));
            }
            note
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::delegation_commands::{
        create_delegation_with_state, start_delegation_with_state, CreateDelegationInput,
        StartDelegationInput,
    };
    use crate::commands::workspace_commands::{
        workspace_prepare_delegation_worktree_with_state, WorkspacePrepareDelegationWorktreeInput,
    };
    use crate::delegation_runtime::on_session_turn_terminal;
    use crate::delegation_runtime::tests::lifecycle::{
        append, fixture, queued_prompts, session, started,
    };
    use dcc_core::domain::delegation::{
        DelegationBudget, DelegationContextPolicy, DelegationStatus,
    };
    use dcc_core::domain::provider::ProviderId;
    use dcc_core::domain::session::{SessionEventKind, SessionId, TurnId};
    use dcc_core::domain::workspace::WorkspaceId;
    use dcc_core::ports::{DelegationRepo, SessionRepo, WorkspaceRepo};
    use std::path::Path;

    fn git(root: &Path, args: &[&str]) {
        let output = std::process::Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .expect("git runs");
        assert!(output.status.success(), "git {args:?}: {output:?}");
    }

    /// The fixture's workspace on a real repository.
    async fn on_a_repository(state: &SessionCommandState, root: &Path) {
        std::fs::create_dir_all(root).expect("repo");
        git(root, &["init", "-q", "-b", "main"]);
        git(root, &["config", "user.email", "t@example.com"]);
        git(root, &["config", "user.name", "T"]);
        std::fs::write(root.join("a.txt"), "a\n").expect("a");
        std::fs::write(root.join("b.txt"), "b\n").expect("b");
        git(root, &["add", "."]);
        git(root, &["commit", "-qm", "base"]);
        let repo = dcc_infra::db::SqliteWorkspaceRepo::open(state.db_path()).expect("repo");
        let id = WorkspaceId("workspace".into());
        let mut workspace = repo
            .get_workspace(&id)
            .await
            .expect("get")
            .expect("workspace");
        workspace.root_path = root.to_string_lossy().to_string();
        repo.save_workspace(&workspace).await.expect("save");
    }

    /// An isolated child of "parent", its worktree made and its turn open.
    async fn isolated_child(state: &SessionCommandState, root: &Path, id: &str) -> Delegation {
        let prepared = workspace_prepare_delegation_worktree_with_state(
            &WorkspaceCommandState::from_session(state),
            WorkspacePrepareDelegationWorktreeInput {
                workspace_root: root.to_string_lossy().to_string(),
                workspace_id: WorkspaceId("workspace".into()),
                parent_session_id: SessionId("parent".into()),
                delegation_key: Some(id.replace('-', "")),
                allow_uncommitted: true,
            },
        )
        .await
        .expect("worktree");
        let mut child = session(id, "claude_code");
        child.working_directory_override = Some(prepared.worktree_path.clone());
        SessionRepo::save_session(state, &child)
            .await
            .expect("child");
        append(state, id, started(&format!("{id}-t"), "implement")).await;
        let created = create_delegation_with_state(
            state,
            CreateDelegationInput {
                parent_session_id: SessionId("parent".into()),
                parent_turn_id: None,
                child_session_id: Some(child.id.clone()),
                delegation_worktree_operation_id: Some(prepared.operation_id),
                workspace_id: WorkspaceId("workspace".into()),
                target_provider_id: ProviderId("claude_code".into()),
                target_model_id: None,
                mode: DelegationMode::Implement,
                prompt: "implement".into(),
                context_policy: DelegationContextPolicy::Minimal,
                budget: DelegationBudget {
                    allow_file_edits: true,
                    ..DelegationBudget::default()
                },
                origin: DelegationOrigin::Agent,
                instruction: Some("implement".into()),
                kind: DelegationKind::Delegation,
                title: Some(id.to_string()),
                proposal_id: None,
            },
        )
        .await
        .expect("delegation")
        .delegation;
        start_delegation_with_state(
            state,
            StartDelegationInput {
                delegation_id: created.id.clone(),
            },
        )
        .await
        .expect("start")
        .delegation
    }

    async fn finish(state: &SessionCommandState, id: &str) {
        append(
            state,
            id,
            SessionEventKind::TurnCompleted {
                turn_id: TurnId(format!("{id}-t")),
            },
        )
        .await;
        on_session_turn_terminal(state.clone(), SessionId(id.into())).await;
    }

    async fn worktree(state: &SessionCommandState, task: &Delegation) -> std::path::PathBuf {
        DelegationWorktreeOperationRepo::get_delegation_worktree_operation_by_delegation_id(
            state, &task.id,
        )
        .await
        .expect("journal")
        .expect("operation")
        .worktree_path
        .into()
    }

    async fn status(state: &SessionCommandState, task: &Delegation) -> DelegationStatus {
        DelegationRepo::get_delegation(state, &task.id)
            .await
            .expect("load")
            .expect("delegation")
            .status
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn siblings_land_in_a_dirty_parent_and_a_conflict_waits_for_the_person() {
        let fixture = fixture().await;
        let state = &fixture.state;
        let root = std::fs::canonicalize(fixture._root.path())
            .expect("root")
            .join("repo");
        on_a_repository(state, &root).await;
        append(state, "parent", started("p-1", "do these in parallel")).await;
        // The parent is mid-work when it splits the pieces.
        std::fs::write(root.join("parent.txt"), "mine\n").expect("parent");

        let one = isolated_child(state, &root, "one").await;
        let two = isolated_child(state, &root, "two").await;
        let clash = isolated_child(state, &root, "clash").await;
        let idle = isolated_child(state, &root, "idle").await;
        std::fs::write(worktree(state, &one).await.join("a.txt"), "one\n").expect("one");
        std::fs::write(worktree(state, &two).await.join("b.txt"), "two\n").expect("two");
        std::fs::write(worktree(state, &clash).await.join("a.txt"), "clash\n").expect("clash");

        for id in ["one", "two", "clash", "idle"] {
            finish(state, id).await;
        }

        let read = |name: &str| std::fs::read_to_string(root.join(name)).expect("file");
        assert_eq!(
            (read("a.txt"), read("b.txt")),
            ("one\n".into(), "two\n".into())
        );
        assert_eq!(read("parent.txt"), "mine\n");
        assert_eq!(status(state, &one).await, DelegationStatus::Completed);
        assert_eq!(status(state, &two).await, DelegationStatus::Completed);
        assert_eq!(status(state, &idle).await, DelegationStatus::Completed);
        assert_eq!(status(state, &clash).await, DelegationStatus::ReviewPending);
        assert!(worktree(state, &clash).await.join("a.txt").exists());

        // The merged ones leave the disk; the held one keeps its worktree.
        for task in [&one, &two, &idle] {
            let path = worktree(state, task).await;
            for _ in 0..100 {
                if !path.exists() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            assert!(!path.exists(), "{path:?} stayed");
        }

        // One message each: a merge is not also reported as a review.
        let told = queued_prompts(state, "parent").await;
        assert_eq!(told.len(), 4, "{told:#?}");
        assert!(told[0].contains("merged these edits into your workspace"));
        assert!(told[2].contains("wrote nothing") && told[2].contains("a.txt"));
        assert!(told[3].contains("changed no files"));
    }
}
