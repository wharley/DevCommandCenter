//! A follow-up to a delegation (`dcc_task_message` with a
//! `dcc_delegate_task` id): the same agent, with all it already read, goes
//! on instead of a new one starting from nothing. While it works, the
//! message steers its turn; once finished, it reopens and its new answer
//! comes back like the first one.

use chrono::Utc;
use dcc_core::domain::delegation::{Delegation, DelegationStatus};
use dcc_core::domain::session::{SessionId, SessionProjection};
use dcc_core::ports::{DelegationRepo, SessionEventRepo};

use crate::commands::delegation_commands::reopen_delegation;
use crate::commands::session_commands::send_turn_with_state;
use crate::delegation_isolated::merges_itself;
use crate::delegation_runtime::{
    busy_checkout_error, child_editing_the_checkout, fail_and_hand_back, hand_back_turn,
    is_edit_capable, last_ended_turn, may_delegate, steer_into_open_turn, FinalizeGuard,
    DCC_TURN_PREFIX,
};
use crate::state::SessionCommandState;

fn follow_up_prompt(message: &str) -> String {
    format!(
        "{DCC_TURN_PREFIX}Message from the session that delegated this task to you:\n\n{message}\n\nThe scope you were given still holds. Your final message goes back to it as the result: make it self-contained."
    )
}

/// Why `delegation` cannot go on, whatever the message.
fn closed_for_good(delegation: &Delegation) -> Option<&'static str> {
    match delegation.status {
        DelegationStatus::Running | DelegationStatus::Queued => None,
        DelegationStatus::Cancelled | DelegationStatus::Draft => {
            Some("this task was cancelled; delegate a new one")
        }
        _ if merges_itself(delegation) => {
            Some("this task worked in a worktree of its own that is done with; delegate a new one")
        }
        DelegationStatus::ReviewPending => {
            Some("this task's edits wait for the human's review; it takes no messages until then")
        }
        DelegationStatus::Completed | DelegationStatus::Failed => None,
    }
}

pub(crate) async fn message_delegation(
    state: &SessionCommandState,
    parent: &SessionId,
    delegation: Delegation,
    message: &str,
) -> Result<Delegation, String> {
    let child = delegation
        .child_session_id
        .clone()
        .ok_or_else(|| "the task has no conversation".to_string())?;
    let _guard = FinalizeGuard::acquire(&delegation.id)
        .ok_or_else(|| "the task is finishing right now; try again".to_string())?;
    // Read again under the guard: it may have finished meanwhile.
    let mut delegation = DelegationRepo::get_delegation(state, &delegation.id)
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "the task no longer exists".to_string())?;
    if let Some(why) = closed_for_good(&delegation) {
        return Err(why.to_string());
    }
    // The same agent may ask from another of its conversations
    // (`task_adoption`): the answer comes back to the one it asked from.
    let moved = delegation.parent_session_id != *parent;
    delegation.parent_session_id = parent.clone();
    let events = SessionEventRepo::list_events_by_session(state, &child)
        .await
        .map_err(|error| error.to_string())?;
    let child_busy = SessionProjection::fold(&events)
        .and_then(|projection| projection.active_turn_id)
        .is_some();
    let prompt = follow_up_prompt(message);
    if delegation.status == DelegationStatus::Running {
        return match steer_into_open_turn(state, &child, &prompt).await {
            Ok(()) => {
                if moved {
                    crate::task_adoption::keep_moved(state, &delegation).await?;
                }
                Ok(delegation)
            }
            Err(_) => Err("the task is working and its provider takes no message mid-turn; send it once DCC delivers the result".to_string()),
        };
    }
    if child_busy {
        return Err("the human is talking to that agent right now; try again later".to_string());
    }
    // More paid work, under the rules of any delegation.
    let turn_id = may_delegate(state, parent).await?;
    if is_edit_capable(&delegation) {
        if let Some(busy) = child_editing_the_checkout(state, parent, Some(&delegation.id)).await? {
            return Err(busy_checkout_error(&busy));
        }
    }
    delegation.status = DelegationStatus::Running;
    delegation.parent_turn_id = turn_id.or(delegation.parent_turn_id);
    // The clock starts over, and the turn that already came back does not
    // count as the answer to this message.
    delegation.started_at = Some(Utc::now().to_rfc3339());
    delegation.reported_turn_id = last_ended_turn(&events).map(|(turn_id, _)| turn_id);
    let delegation = reopen_delegation(state, delegation).await?;

    let mut turn = hand_back_turn(&child, prompt);
    turn.approval_policy = delegation.budget.approval_policy;
    turn.effort = delegation.budget.effort.clone();
    let (state, id) = (state.clone(), delegation.id.clone());
    tokio::spawn(async move {
        if let Err(error) = send_turn_with_state(&state, turn).await {
            eprintln!("[DCC] delegation follow-up failed to start: {error}");
            fail_and_hand_back(&state, &id, &error).await;
        }
    });
    Ok(delegation)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delegation_runtime::tests::lifecycle::{
        append, fixture, queued_prompts, running_delegation, started,
    };
    use crate::delegation_runtime::{
        message_task, on_session_turn_terminal, reconcile_running_delegations,
    };
    use dcc_core::domain::delegation::DelegationOrigin;
    use dcc_core::domain::session::{AssistantMessagePhase, SessionEventKind, TurnId};

    async fn child_answers(state: &SessionCommandState, turn: &str, prompt: &str, text: &str) {
        let turn_id = TurnId(turn.to_string());
        append(state, "child", started(turn, prompt)).await;
        append(
            state,
            "child",
            SessionEventKind::TurnAssistantMessageCompleted {
                turn_id: turn_id.clone(),
                message_id: format!("m-{turn}"),
                phase: AssistantMessagePhase::FinalAnswer,
                content: Some(text.to_string()),
            },
        )
        .await;
        append(state, "child", SessionEventKind::TurnCompleted { turn_id }).await;
    }

    async fn stored(state: &SessionCommandState, task: &Delegation) -> Delegation {
        DelegationRepo::get_delegation(state, &task.id)
            .await
            .expect("load")
            .expect("delegation")
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_reopened_delegation_does_not_hand_back_its_old_answer() {
        let fixture = fixture().await;
        let state = &fixture.state;
        let task = running_delegation(state, DelegationOrigin::Agent).await;
        append(state, "parent", started("p-1", "work")).await;
        child_answers(state, "c-1", "review", "First answer.").await;
        let child = SessionId("child".into());
        on_session_turn_terminal(state.clone(), child.clone()).await;
        assert_eq!(queued_prompts(state, "parent").await.len(), 1);

        // Reopened, as `message_delegation` saves it, before its turn starts.
        let events = SessionEventRepo::list_events_by_session(state, &child)
            .await
            .expect("history");
        let mut reopened = stored(state, &task).await;
        reopened.status = DelegationStatus::Running;
        reopened.started_at = Some(Utc::now().to_rfc3339());
        reopened.reported_turn_id = last_ended_turn(&events).map(|(id, _)| id);
        DelegationRepo::save_delegation(state, &reopened)
            .await
            .expect("save");
        on_session_turn_terminal(state.clone(), child.clone()).await;
        reconcile_running_delegations(state).await;
        assert_eq!(stored(state, &task).await.status, DelegationStatus::Running);
        assert_eq!(queued_prompts(state, "parent").await.len(), 1);

        child_answers(state, "c-2", "[DCC] Message", "Second answer.").await;
        on_session_turn_terminal(state.clone(), child).await;
        let told = queued_prompts(state, "parent").await;
        assert_eq!(told.len(), 2);
        assert!(told[1].contains("Second answer.") && !told[1].contains("First answer."));
        assert_eq!(
            stored(state, &task).await.status,
            DelegationStatus::Completed
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_follow_up_that_never_started_fails_instead_of_hanging() {
        let fixture = fixture().await;
        let state = &fixture.state;
        let mut task = running_delegation(state, DelegationOrigin::Agent).await;
        append(state, "parent", started("p-1", "work")).await;
        child_answers(state, "c-1", "review", "First answer.").await;
        task.reported_turn_id = Some(TurnId("c-1".into()));
        task.started_at = Some((Utc::now() - chrono::Duration::hours(1)).to_rfc3339());
        DelegationRepo::save_delegation(state, &task)
            .await
            .expect("save");
        reconcile_running_delegations(state).await;
        assert_eq!(stored(state, &task).await.status, DelegationStatus::Failed);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_follow_up_keeps_the_rules_of_a_new_delegation() {
        let fixture = fixture().await;
        let state = &fixture.state;
        let parent = SessionId("parent".into());
        let mut task = running_delegation(state, DelegationOrigin::Agent).await;
        child_answers(state, "c-1", "review", "Done.").await;
        task.status = DelegationStatus::Completed;
        DelegationRepo::save_delegation(state, &task)
            .await
            .expect("save");

        // From a result DCC delivered: the person did not ask for more.
        append(
            state,
            "parent",
            started("p-1", "[DCC] Delegated review task finished"),
        )
        .await;
        let error = message_task(state, &parent, &task.id.0, "and the tests?")
            .await
            .expect_err("refused");
        assert!(error.contains("started by DCC"), "{error}");

        for (status, why) in [
            (DelegationStatus::Cancelled, "cancelled"),
            (DelegationStatus::ReviewPending, "review"),
        ] {
            task.status = status;
            DelegationRepo::save_delegation(state, &task)
                .await
                .expect("save");
            let error = message_task(state, &parent, &task.id.0, "more")
                .await
                .expect_err("refused");
            assert!(error.contains(why), "{error}");
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_person_turn_reopens_a_finished_delegation() {
        let fixture = fixture().await;
        let state = &fixture.state;
        let parent = SessionId("parent".into());
        let mut task = running_delegation(state, DelegationOrigin::Agent).await;
        child_answers(state, "c-1", "review", "Done.").await;
        task.status = DelegationStatus::Completed;
        task.budget.effort = Some("high".into());
        DelegationRepo::save_delegation(state, &task)
            .await
            .expect("save");
        append(state, "parent", started("p-2", "ask it about the tests")).await;
        match message_task(state, &parent, &task.id.0, "and the tests?").await {
            Ok(reopened) => {
                assert_eq!(reopened.status, DelegationStatus::Running);
                assert_eq!(reopened.reported_turn_id, Some(TurnId("c-1".into())));
                assert_eq!(reopened.parent_turn_id, Some(TurnId("p-2".into())));
                assert_eq!(reopened.budget.effort.as_deref(), Some("high"));
            }
            // A machine without that provider refuses it, before reopening.
            Err(error) => {
                assert!(error.contains("provider"), "{error}");
                assert_eq!(
                    stored(state, &task).await.status,
                    DelegationStatus::Completed
                );
            }
        }
    }
}
