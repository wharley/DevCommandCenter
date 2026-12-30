//! The agent's tests of a task (`dcc_core::domain::test_run`): each change
//! is a session event carrying the whole record, so the conversation's card
//! reads back like the rest, here and on a task's machine.

use dcc_core::domain::provider::ProviderApprovalPolicy;
use dcc_core::domain::test_run::TestRun;
use dcc_core::ports::events::CoreEvent;

use super::*;

/// The turn an agent asks for a test in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestingTurn {
    pub turn_id: TurnId,
    pub full_access: bool,
    /// Nothing may be written nor run in it.
    pub read_only: bool,
    pub over: bool,
    /// The tests of this turn, each as it was last seen.
    pub runs: Vec<TestRun>,
}

fn testing_turn(events: &[SessionEventRecord]) -> Option<TestingTurn> {
    let (turn_id, full_access, read_only) = events.iter().rev().find_map(|event| match &event.kind {
        SessionEventKind::TurnStarted {
            turn_id,
            approval_policy,
            plan_mode,
            ..
        } => Some((
            turn_id.clone(),
            *approval_policy == Some(ProviderApprovalPolicy::FullAccess),
            *approval_policy == Some(ProviderApprovalPolicy::ReadOnly) || *plan_mode == Some(true),
        )),
        _ => None,
    })?;
    let mut runs: Vec<TestRun> = Vec::new();
    for event in events {
        let SessionEventKind::TestRunUpdated { turn_id: of, run } = &event.kind else {
            continue;
        };
        if *of != turn_id {
            continue;
        }
        match runs.iter_mut().find(|known| known.id == run.id) {
            Some(known) => *known = run.clone(),
            None => runs.push(run.clone()),
        }
    }
    let over = events.iter().any(|event| match &event.kind {
        SessionEventKind::TurnCompleted { turn_id: of, .. }
        | SessionEventKind::TurnAborted { turn_id: of, .. } => *of == turn_id,
        _ => false,
    });
    Some(TestingTurn {
        turn_id,
        full_access,
        read_only,
        over,
        runs,
    })
}

impl SessionCommandState {
    pub async fn testing_turn(&self, session_id: &SessionId) -> Result<Option<TestingTurn>> {
        let events = SessionEventRepo::list_events_by_session(self, session_id).await?;
        Ok(testing_turn(&events))
    }

    /// Keeps `run` as it is now and tells the windows and phones.
    pub async fn record_test_run(
        &self,
        session_id: &SessionId,
        turn_id: &TurnId,
        run: TestRun,
    ) -> Result<()> {
        self.append_and_publish_session_event(
            session_id,
            SessionEventKind::TestRunUpdated {
                turn_id: turn_id.clone(),
                run: run.clone(),
            },
            CoreEvent::SessionTestRunUpdated {
                session_id: session_id.0.clone(),
                turn_id: turn_id.0.clone(),
                run,
            },
        )
        .await
    }
}
