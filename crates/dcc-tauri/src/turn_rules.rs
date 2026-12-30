//! The project rules (and skills, `turn_skills`) reach every provider on
//! every turn: before a turn
//! starts, the block in the checkout's `CLAUDE.md`, `AGENTS.md` and
//! `GEMINI.md` is written again from the rules (`dcc_infra::project_rules`).
//! Those files are often git-ignored, so a new worktree comes without them;
//! a rule saved in the project's folder and not committed yet reaches its
//! worktrees too. Only what differs is written, before the turn's capture
//! starts, so it never counts as the agent's change.

use dcc_core::domain::workspace::WorkspaceId;
use dcc_core::ports::WorkspaceRepo;
use dcc_infra::db::SqliteWorkspaceRepo;
use dcc_infra::project_rules::{compile_rules_from, rules_source};
use dcc_infra::project_testing::testing_source;

use crate::state::SessionCommandState;

/// Puts the rules' block in place in the task's checkout. A failure only
/// leaves the files as they were; the turn goes on.
pub(crate) async fn ensure_rules_for_turn(state: &SessionCommandState, task: &WorkspaceId) {
    let Ok(repo) = SqliteWorkspaceRepo::open(state.db_path()) else {
        return;
    };
    let Ok(Some(workspace)) = repo.get_workspace(task).await else {
        return;
    };
    let project_root = workspace.root_path.trim().to_string();
    let checkout = workspace
        .worktree_path
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| project_root.clone());
    if checkout.is_empty() {
        return;
    }
    // The team's decisions go to the memory beside the turn (`turn_decisions`).
    let record_dir = state
        .db_path()
        .parent()
        .map(|dir| dir.join("decision-pages"));
    if let Some(record_dir) = record_dir {
        crate::turn_decisions::remember_for_turn(
            &workspace.project_id.0,
            &checkout,
            &project_root,
            record_dir,
        );
    }
    let written = tokio::task::spawn_blocking(move || {
        let source = rules_source(&checkout, &project_root).to_string();
        let testing = testing_source(&checkout, &project_root).to_string();
        let rules = compile_rules_from(&source, &testing, &checkout);
        // The skills too, in each provider's place (`turn_skills`).
        let skills = crate::turn_skills::ensure_skills_in(&checkout, &project_root);
        // Out of the task's changes (`turn_exclude`).
        if let Err(error) = crate::turn_exclude::hide_generated(&checkout) {
            eprintln!("[DCC] generated files not hidden from git: {error}");
        }
        (rules, skills)
    })
    .await;
    if let Ok((rules, skills)) = written {
        if let Err(error) = rules {
            eprintln!("[DCC] project rules not written before the turn: {error}");
        }
        if let Err(error) = skills {
            eprintln!("[DCC] project skills not written before the turn: {error}");
        }
    }
}
