//! How much of a task's answer goes back to the agent that opened it. A
//! task that changed files hands back its first lines: the detail is in its
//! diff. A task of its own that changed nothing was a question, and its
//! answer is the result, so it goes whole.

use dcc_core::domain::delegation::{Delegation, DelegationKind};

/// A whole answer; past this it is cut like any other text to a model.
pub const WHOLE_ANSWER_CHARS: usize = 12_000;

/// Whether what `task` answered is its result.
pub fn is_the_result(task: &Delegation) -> bool {
    task.kind == DelegationKind::Task
        && task.budget.new_task.is_some()
        && task.touched_files.is_empty()
}

/// How many characters of `task`'s answer go along; `short` for one whose
/// result is its changes.
pub fn answer_chars(task: &Delegation, short: usize) -> usize {
    if is_the_result(task) {
        WHOLE_ANSWER_CHARS
    } else {
        short
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delegation_runtime::task_result_turn;

    fn task(files: &[&str]) -> Delegation {
        serde_json::from_value(serde_json::json!({
            "id": "t-1",
            "parentSessionId": "home",
            "parentTurnId": "m-1",
            "childSessionId": "child",
            "workspaceId": "w-home",
            "targetProviderId": "codex",
            "mode": "implement",
            "status": "running",
            "prompt": "",
            "contextPolicy": { "type": "minimal" },
            "budget": {
                "turnLimit": null, "timeoutSeconds": null, "allowFileEdits": true,
                "newTask": {
                    "projectId": "dcc", "project": "DCC", "rootPath": "/repo",
                    "baseBranch": "main", "worktree": true
                }
            },
            "resultSummary": format!("{}fim", "a".repeat(3_000)),
            "touchedFiles": files,
            "diffSummary": null,
            "validationSummary": null,
            "createdAt": "2026-12-11T10:00:00Z",
            "updatedAt": "2026-12-11T10:00:00Z",
            "kind": "task",
            "title": "Telas",
        }))
        .expect("a task")
    }

    #[test]
    fn an_answer_that_is_the_result_goes_whole() {
        let status = task_result_turn(&task(&[]), None, &[]);
        assert!(status.contains("aaafim"), "{status}");
        assert!(status.contains("It changed nothing"));
        // What it changed is the result: its first lines are enough.
        let status = task_result_turn(&task(&["src/a.ts"]), None, &[]);
        assert!(!status.contains("aaafim") && status.contains("[truncated]"));
        assert!(status.contains("The human can open the task"));
        // Stopped halfway, nothing is a result yet.
        let status = task_result_turn(&task(&[]), Some("stopped"), &[]);
        assert!(!status.contains("It changed nothing"));
    }
}
