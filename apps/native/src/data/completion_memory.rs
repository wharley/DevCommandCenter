//! Completing a task sends its conversations to ai-memory, in the background
//! and on the backend this process hosts, as the API's completion does
//! (`complete_workspace_with_state`). A failure stays in the outbox and the
//! periodic drain retries it; deleting the task later still requires it.

use dcc_core::domain::workspace::WorkspaceId;

use crate::data::host;

/// Never blocks the completion: without a hosted backend nothing runs here,
/// and the deletion checkpoint exports what is still missing.
pub fn export_after_completion(tasks: Vec<WorkspaceId>) {
    let Some(hosted) = host::current() else {
        return;
    };
    let workspace = hosted.workspace.clone();
    host::spawn(async move {
        if let Err(error) = workspace
            .checkpoint_ai_memory_for_workspaces(&tasks, false)
            .await
        {
            eprintln!("[dcc-native] completion memory checkpoint failed: {error}");
        }
    });
}
