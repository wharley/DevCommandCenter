//! `dcc_task_answer`: the parent agent answers a question one of its tasks
//! stopped on (`dcc_tauri::delegation_questions`). Only questions: an
//! approval a task waits for is the person's to give, and no tool gives it.

use dcc_core::domain::delegation::{Delegation, DelegationStatus};
use dcc_core::domain::session::SessionId;
use dcc_tauri::delegation_questions::{answer_question, child_hold, ChildHold};
use dcc_tauri::state::SessionCommandState;
use serde::Deserialize;
use serde_json::{json, Value};

pub const NAME: &str = "dcc_task_answer";
const MAX_ANSWERS: usize = 10;
const MAX_ANSWER_CHARS: usize = 4_000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TaskAnswerArgs {
    task_id: String,
    request_id: String,
    answers: Vec<String>,
}

pub fn definition() -> Value {
    json!({
        "name": NAME,
        "description": "Answer the question one of your tasks stopped on. DCC tells you with a message starting with [DCC] Task … asks a question, or dcc_task_status shows it under pendingQuestion. Answer only when the answer follows from the brief you gave or from what the human told you in this conversation; otherwise ask the human here and answer once they reply. Never guess, and never decide for the human. It works from a [DCC] turn too. Approvals a task waits for (waitingForApproval) are the human's alone: tell them, there is no tool for it.",
        "inputSchema": {
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "taskId": {"type": "string", "minLength": 1, "maxLength": 64},
                "requestId": {"type": "string", "minLength": 1, "maxLength": 256, "description": "The question's id, as the message gives it."},
                "answers": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": MAX_ANSWERS,
                    "items": {"type": "string", "minLength": 1, "maxLength": MAX_ANSWER_CHARS},
                    "description": "One answer for each question, in the order they were asked: an option's label, or your own text."
                }
            },
            "required": ["taskId", "requestId", "answers"]
        },
        "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false}
    })
}

fn parse(arguments: Option<Value>) -> Option<TaskAnswerArgs> {
    let id = |value: &str, max: usize| {
        let value = value.trim();
        !value.is_empty() && value.len() <= max && !value.chars().any(char::is_control)
    };
    arguments
        .and_then(|arguments| serde_json::from_value::<TaskAnswerArgs>(arguments).ok())
        .filter(|args| {
            id(&args.task_id, 64)
                && id(&args.request_id, 256)
                && (1..=MAX_ANSWERS).contains(&args.answers.len())
                && args.answers.iter().all(|answer| {
                    !answer.trim().is_empty() && answer.chars().count() <= MAX_ANSWER_CHARS
                })
        })
}

pub fn call_is_well_formed(arguments: &Option<Value>) -> bool {
    parse(arguments.clone()).is_some()
}

pub async fn answer(
    sessions: &SessionCommandState,
    parent: &SessionId,
    arguments: Option<Value>,
) -> Result<Delegation, String> {
    let args = parse(arguments).ok_or("invalid dcc_task_answer arguments")?;
    answer_question(
        sessions,
        parent,
        &args.task_id,
        &args.request_id,
        args.answers,
    )
    .await
}

/// Adds what holds the task to its view, when something does.
pub async fn add_hold(sessions: &SessionCommandState, task: &Delegation, view: &mut Value) {
    if task.status == DelegationStatus::Running {
        show_hold(&child_hold(sessions, task).await, view);
    }
}

fn show_hold(hold: &ChildHold, view: &mut Value) {
    if let Some(pending) = &hold.question {
        view["pendingQuestion"] = json!({
            "requestId": pending.request_id,
            "questions": pending.questions.iter().map(|question| json!({
                "question": question.question,
                "options": question.options.iter().map(|option| json!({
                    "label": option.label,
                    "description": option.description,
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        });
    }
    if hold.approval {
        view["waitingForApproval"] = json!(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_names_its_task_and_question() {
        let ok = |value: Value| call_is_well_formed(&Some(value));
        assert!(ok(
            json!({"taskId": "t", "requestId": "r", "answers": ["SQLite"]})
        ));
        for bad in [
            json!({"taskId": "t", "requestId": "r", "answers": []}),
            json!({"taskId": "t", "requestId": "r", "answers": [" "]}),
            json!({"taskId": "t", "answers": ["x"]}),
            json!({"taskId": "", "requestId": "r", "answers": ["x"]}),
            json!({"taskId": "t", "requestId": "r", "answers": ["x"], "allow": true}),
        ] {
            assert!(!ok(bad.clone()), "{bad}");
        }
    }

    #[test]
    fn the_view_says_what_holds_the_task() {
        let mut view = json!({});
        show_hold(&ChildHold::default(), &mut view);
        assert_eq!(view, json!({}));
        show_hold(
            &ChildHold {
                question: None,
                approval: true,
            },
            &mut view,
        );
        assert_eq!(view, json!({"waitingForApproval": true}));
    }
}
