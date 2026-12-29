//! A child's question reaches the agent that delegated to it. The parent
//! answers when the answer follows from the brief or from what the person
//! said, and otherwise asks the person; the person can still answer it in
//! the child, and the first answer wins. Approvals never come this way:
//! letting a child do something is the person's to decide.

use dcc_core::application::{list_turn_queue, remove_queued_turn, RemoveQueuedTurnInput};
use dcc_core::domain::delegation::{Delegation, DelegationOrigin, DelegationStatus};
use dcc_core::domain::room_question::{pending_question, PendingQuestion};
use dcc_core::domain::session::{
    open_turn_request_events, SessionEventKind, SessionEventRecord, SessionId,
};
use dcc_core::ports::provider::ProviderUserInputAnswer;
use dcc_core::ports::{DelegationRepo, SessionEventRepo};

use crate::commands::session_commands::{
    respond_to_user_input_with_state, RespondToUserInputInput,
};
use crate::delegation_runtime::{agent_label, delegation_for_parent, deliver_result, task_name};
use crate::state::SessionCommandState;

const MAX_ANSWER_CHARS: usize = 4_000;

/// What holds a running child, as `dcc_task_status` and `dcc_task_wait` say it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChildHold {
    pub question: Option<PendingQuestion>,
    /// An approval only the person can give.
    pub approval: bool,
}

/// Whether the parent hears this child's questions. A task in another
/// project (`agent_task`) shows them in its agent's room already.
fn parent_hears(delegation: &Delegation) -> bool {
    delegation.origin == DelegationOrigin::Agent
        && delegation.status == DelegationStatus::Running
        && delegation.budget.new_task.is_none()
}

async fn child_events(
    state: &SessionCommandState,
    delegation: &Delegation,
) -> Vec<SessionEventRecord> {
    match delegation.child_session_id.as_ref() {
        Some(child) => SessionEventRepo::list_events_by_session(state, child)
            .await
            .unwrap_or_default(),
        None => Vec::new(),
    }
}

pub async fn child_hold(state: &SessionCommandState, delegation: &Delegation) -> ChildHold {
    if delegation.status != DelegationStatus::Running {
        return ChildHold::default();
    }
    let events = child_events(state, delegation).await;
    ChildHold {
        question: pending_question(&events),
        approval: open_turn_request_events(&events)
            .iter()
            .any(|event| matches!(event.kind, SessionEventKind::TurnPermissionRequested { .. })),
    }
}

/// The question a parent about to wait should read instead of waiting.
pub(crate) async fn question_for_waiter(
    state: &SessionCommandState,
    delegation: &Delegation,
) -> Option<String> {
    if !parent_hears(delegation) {
        return None;
    }
    pending_question(&child_events(state, delegation).await)
        .map(|question| question_turn(delegation, &question))
}

fn request_line(request_id: &str) -> String {
    format!("Request: {request_id}")
}

/// The `[DCC] …` turn that brings the question to the parent.
fn question_turn(delegation: &Delegation, pending: &PendingQuestion) -> String {
    let mut lines = vec![
        format!(
            "[DCC] Task \"{}\" asks a question — {} (task {}).",
            task_name(delegation),
            agent_label(delegation),
            delegation.id.0
        ),
        request_line(&pending.request_id),
    ];
    for (index, question) in pending.questions.iter().enumerate() {
        lines.push(String::new());
        lines.push(format!("{}. {}", index + 1, question.question.trim()));
        for option in &question.options {
            let description = option.description.trim();
            lines.push(if description.is_empty() || description == option.label {
                format!("   - {}", option.label)
            } else {
                format!("   - {}: {description}", option.label)
            });
        }
    }
    lines.extend([
        String::new(),
        "The task is stopped until this is answered. Answer with dcc_task_answer only when the answer follows from the brief you gave or from what the human told you; otherwise ask the human here and answer once they reply. Never guess, and never answer for the human on something that is theirs to decide. They may also answer it in the task itself.".to_string(),
    ]);
    lines.join("\n")
}

/// Off the provider's event path.
pub(crate) fn spawn_on_child_question(state: &SessionCommandState, session_id: &SessionId) {
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        let (state, session_id) = (state.clone(), session_id.clone());
        handle.spawn(async move { on_child_question(&state, &session_id).await });
    }
}

/// `child` asked something, or one of its questions was answered: the
/// parent hears the one that waits now, once, and no longer hears of the
/// ones that do not.
pub(crate) async fn on_child_question(state: &SessionCommandState, child: &SessionId) {
    // Two events of one child must not both find its question untold.
    static TELLING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = TELLING.lock().await;
    let Ok(Some(delegation)) = DelegationRepo::get_delegation_by_child_session(state, child).await
    else {
        return;
    };
    let pending = pending_question(&child_events(state, &delegation).await)
        .filter(|_| parent_hears(&delegation));
    withdraw_questions(state, &delegation, pending.as_ref()).await;
    let Some(pending) = pending else {
        return;
    };
    if !first_telling(&delegation, &pending) {
        return;
    }
    deliver_result(state, &delegation, question_turn(&delegation, &pending)).await;
}

/// Each question is told once per run of the app; a question does not
/// outlive the provider process that asked it.
fn first_telling(delegation: &Delegation, pending: &PendingQuestion) -> bool {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};
    static TOLD: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    TOLD.get_or_init(|| Mutex::new(HashSet::new()))
        .lock()
        .is_ok_and(|mut told| told.insert(format!("{}:{}", delegation.id.0, pending.request_id)))
}

/// Takes this child's questions out of the parent's queue, except `keep`:
/// an answered one would only wake the parent for nothing.
pub(crate) async fn withdraw_questions(
    state: &SessionCommandState,
    delegation: &Delegation,
    keep: Option<&PendingQuestion>,
) {
    let parent = &delegation.parent_session_id;
    let Ok(queue) = list_turn_queue(state, parent).await else {
        return;
    };
    let marker = format!("(task {}).", delegation.id.0);
    for queued in queue {
        let mut lines = queued.prompt.lines();
        let is_question = lines.next().is_some_and(|line| {
            line.starts_with("[DCC] Task \"")
                && line.contains("\" asks a question — ")
                && line.ends_with(&marker)
        });
        let kept = keep.is_some_and(|keep| lines.next() == Some(&request_line(&keep.request_id)));
        if !is_question || kept {
            continue;
        }
        if let Err(error) = remove_queued_turn(
            state,
            state,
            RemoveQueuedTurnInput {
                session_id: parent.clone(),
                queued_turn_id: queued.id,
            },
        )
        .await
        {
            eprintln!("[DCC] answered task question stayed queued: {error}");
        }
    }
}

/// `dcc_task_answer`: `answers` in the order the questions were asked.
pub async fn answer_question(
    state: &SessionCommandState,
    parent: &SessionId,
    task_id: &str,
    request_id: &str,
    answers: Vec<String>,
) -> Result<Delegation, String> {
    let delegation = delegation_for_parent(state, parent, task_id).await?;
    if !parent_hears(&delegation) {
        return Err("this task is not waiting on an answer from you".to_string());
    }
    let child = delegation
        .child_session_id
        .clone()
        .ok_or_else(|| "the task has no conversation".to_string())?;
    let pending = pending_question(&child_events(state, &delegation).await)
        .filter(|pending| pending.request_id == request_id.trim())
        .ok_or_else(|| {
            "that question no longer waits: it was answered or the task moved on".to_string()
        })?;
    if answers.len() != pending.questions.len() {
        return Err(format!(
            "the task asked {} question(s); send one answer for each, in order",
            pending.questions.len()
        ));
    }
    if answers
        .iter()
        .any(|answer| answer.trim().is_empty() || answer.chars().count() > MAX_ANSWER_CHARS)
    {
        return Err(format!(
            "each answer needs text, up to {MAX_ANSWER_CHARS} characters"
        ));
    }
    let answers = pending
        .questions
        .iter()
        .zip(answers)
        .map(|(question, answer)| ProviderUserInputAnswer {
            question: question.question.clone(),
            answer: answer.trim().to_string(),
        })
        .collect();
    respond_to_user_input_with_state(
        state,
        RespondToUserInputInput {
            session_id: child.0,
            request_id: pending.request_id,
            answers,
        },
    )
    .await
    .map_err(|error| error.to_string())?;
    Ok(delegation)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delegation_runtime::tests::lifecycle::{
        append, fixture, queued_prompts, running_delegation, started,
    };
    use crate::delegation_runtime::{on_session_turn_terminal, wait_for_delegation};
    use dcc_core::domain::session::TurnId;
    use dcc_core::ports::provider::{ProviderUserInputOption, ProviderUserInputQuestion};
    use std::time::Duration;

    fn asks(request: &str, text: &str) -> SessionEventKind {
        SessionEventKind::TurnUserInputRequested {
            turn_id: TurnId("c-1".into()),
            request_id: request.into(),
            questions: vec![ProviderUserInputQuestion {
                id: "q".into(),
                header: "Banco".into(),
                question: text.into(),
                options: vec![ProviderUserInputOption {
                    label: "SQLite".into(),
                    description: "local".into(),
                }],
            }],
        }
    }

    fn answered(request: &str) -> SessionEventKind {
        SessionEventKind::TurnUserInputResolved {
            turn_id: TurnId("c-1".into()),
            request_id: request.into(),
            answers: Vec::new(),
        }
    }

    fn child() -> SessionId {
        SessionId("child".into())
    }

    /// What still waits in the parent's queue.
    async fn waiting(state: &SessionCommandState) -> Vec<String> {
        list_turn_queue(state, &SessionId("parent".into()))
            .await
            .expect("queue")
            .into_iter()
            .map(|turn| turn.prompt)
            .collect()
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_question_reaches_the_parent_once_and_leaves_when_answered() {
        let fixture = fixture().await;
        let state = &fixture.state;
        let task = running_delegation(state, DelegationOrigin::Agent).await;
        append(state, "parent", started("p-1", "work")).await;
        append(state, "child", started("c-1", "review")).await;
        append(state, "child", asks("r-1", "Which database?")).await;

        on_child_question(state, &child()).await;
        on_child_question(state, &child()).await;

        let told = queued_prompts(state, "parent").await;
        assert_eq!(told.len(), 1);
        assert!(told[0].starts_with("[DCC] Task \"Review the sidebar diff.\" asks a question — "));
        assert!(told[0].contains("Request: r-1") && told[0].contains("- SQLite: local"));
        assert!(told[0].contains(&task.id.0));

        // The next one takes its place when the person answers in the child.
        append(state, "child", asks("r-2", "Which port?")).await;
        on_child_question(state, &child()).await;
        assert_eq!(waiting(state).await.len(), 1);
        append(state, "child", answered("r-1")).await;
        on_child_question(state, &child()).await;
        let left = waiting(state).await;
        assert_eq!(left.len(), 1);
        assert!(left[0].contains("Request: r-2"));

        // The turn ending takes the last one out too.
        append(
            state,
            "child",
            SessionEventKind::TurnAborted {
                turn_id: TurnId("c-1".into()),
                reason: Some("stopped".into()),
            },
        )
        .await;
        on_session_turn_terminal(state.clone(), child()).await;
        assert!(!waiting(state)
            .await
            .iter()
            .any(|p| p.contains("asks a question")));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_person_started_delegation_keeps_its_questions_to_the_person() {
        let fixture = fixture().await;
        let state = &fixture.state;
        let task = running_delegation(state, DelegationOrigin::Person).await;
        append(state, "parent", started("p-1", "work")).await;
        append(state, "child", started("c-1", "review")).await;
        append(state, "child", asks("r-1", "Which database?")).await;
        on_child_question(state, &child()).await;
        assert!(queued_prompts(state, "parent").await.is_empty());
        let parent = SessionId("parent".into());
        assert!(
            answer_question(state, &parent, &task.id.0, "r-1", vec!["SQLite".into()])
                .await
                .is_err()
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_waiting_parent_gets_the_question_and_the_result_still_comes() {
        let fixture = fixture().await;
        let state = &fixture.state;
        let task = running_delegation(state, DelegationOrigin::Agent).await;
        let parent = SessionId("parent".into());
        append(state, "parent", started("p-1", "work")).await;
        append(state, "child", started("c-1", "review")).await;
        let wait = Duration::from_secs(5);
        let (outcome, ()) = tokio::join!(
            wait_for_delegation(state, &parent, &task.id.0, wait),
            async {
                tokio::time::sleep(Duration::from_millis(50)).await;
                append(state, "child", asks("r-1", "Which database?")).await;
                on_child_question(state, &child()).await;
            }
        );
        let outcome = outcome.expect("wait");
        assert!(outcome.result.expect("question").contains("Request: r-1"));
        assert!(!outcome.timed_out);
        assert!(queued_prompts(state, "parent").await.is_empty());
        // Waiting again answers at once: it is still stopped there.
        let again = wait_for_delegation(state, &parent, &task.id.0, wait)
            .await
            .expect("wait");
        assert!(again.result.expect("question").contains("Request: r-1"));

        append(state, "child", answered("r-1")).await;
        append(
            state,
            "child",
            SessionEventKind::TurnCompleted {
                turn_id: TurnId("c-1".into()),
            },
        )
        .await;
        on_session_turn_terminal(state.clone(), child()).await;
        let told = queued_prompts(state, "parent").await;
        assert_eq!(told.len(), 1);
        assert!(told[0].contains("finished"));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn an_answer_must_fit_the_question_that_waits() {
        let fixture = fixture().await;
        let state = &fixture.state;
        let task = running_delegation(state, DelegationOrigin::Agent).await;
        append(state, "child", started("c-1", "review")).await;
        append(state, "child", asks("r-1", "Which database?")).await;
        let parent = SessionId("parent".into());
        let answer = |request: &'static str, answers: &[&str]| {
            let answers = answers.iter().map(|a| a.to_string()).collect();
            answer_question(state, &parent, &task.id.0, request, answers)
        };
        assert!(answer("r-0", &["x"])
            .await
            .unwrap_err()
            .contains("no longer waits"));
        assert!(answer("r-1", &[]).await.unwrap_err().contains("1 question"));
        assert!(answer("r-1", &["  "])
            .await
            .unwrap_err()
            .contains("needs text"));
        // Another conversation cannot answer for it.
        let stranger = SessionId("child".into());
        assert!(
            answer_question(state, &stranger, &task.id.0, "r-1", vec!["x".into()])
                .await
                .is_err()
        );
        let hold = child_hold(state, &task).await;
        assert_eq!(hold.question.expect("question").request_id, "r-1");
        assert!(!hold.approval);
    }
}
