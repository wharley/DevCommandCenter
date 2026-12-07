//! A3: right after a task's worktree is created, its dependencies come from
//! the project's checkout in the background (`dcc_infra::worktree_deps`).
//! Creation never waits; the setup report gets one step the composer's rail
//! reads: copying, ready, or why not. Nothing applies, nothing is written.

use std::path::Path;

use dcc_core::domain::dependency_clone::{DependencyClone, STEP_COMMAND};
use dcc_core::domain::workspace::{Workspace, WorkspaceId};
use dcc_infra::db::SqliteWorkspaceRepo;
use dcc_infra::worktree_deps::{self, Cloned, Planned};

pub(crate) fn schedule_dependency_clone(repo: &SqliteWorkspaceRepo, workspace: &Workspace) {
    let Some(worktree) = workspace.worktree_path.clone() else {
        return;
    };
    let (repo, id, source) = (
        repo.clone(),
        workspace.id.clone(),
        workspace.root_path.clone(),
    );
    crate::rt::spawn_blocking(move || {
        run(&repo, &id, Path::new(&source), Path::new(&worktree));
    });
}

fn run(repo: &SqliteWorkspaceRepo, id: &WorkspaceId, source: &Path, worktree: &Path) {
    let source_path = source.to_string_lossy().to_string();
    let record = |state: Option<DependencyClone>| {
        let written = repo.update_setup_report(id, |report| {
            report.steps.retain(|step| step.command != STEP_COMMAND);
            if let Some(state) = state {
                report.steps.push(state.step(&source_path));
            }
            super::workspace_commands::recompute_workspace_setup_status(report);
        });
        if let Err(error) = written {
            eprintln!("[dcc] dependencies: report not saved: {error}");
        }
    };
    let now = || chrono::Utc::now().timestamp();
    match worktree_deps::plan(source, worktree) {
        Planned::Nothing => {}
        Planned::Skip(reason, file) => record(Some(DependencyClone::Skipped {
            reason,
            file,
            at: now(),
        })),
        Planned::Clone(plan) => {
            record(Some(DependencyClone::Copying { at: now() }));
            let state = match worktree_deps::clone(&plan, worktree_deps::DEADLINE) {
                Cloned::Ready { folders, millis } => {
                    eprintln!(
                        "[dcc] dependencies: {folders} node_modules cloned in {millis} ms into {}",
                        worktree.display()
                    );
                    Some(DependencyClone::Ready {
                        folders,
                        millis,
                        at: now(),
                    })
                }
                Cloned::Skip(reason) => Some(DependencyClone::Skipped {
                    reason,
                    file: None,
                    at: now(),
                }),
                Cloned::Nothing => None,
            };
            record(state);
        }
    }
}
