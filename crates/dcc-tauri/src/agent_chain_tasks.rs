//! The tasks an agent's conversation opened, as its chain sees them
//! (`dcc_core::domain::agent_chain_tasks`): which still work.

use dcc_core::domain::agent_chain_tasks::ChainTask;
use dcc_core::domain::delegation::DelegationStatus;
use dcc_core::domain::session::{SessionId, SessionProjection};
use dcc_core::ports::{DelegationRepo, SessionEventRepo};

use crate::state::SessionCommandState;

pub async fn chain_tasks(
    state: &SessionCommandState,
    session_id: &SessionId,
) -> Result<Vec<ChainTask>, String> {
    let text = |error: dcc_core::CoreError| error.to_string();
    let delegations = DelegationRepo::list_delegations(state, None, Some(session_id))
        .await
        .map_err(text)?;
    let mut tasks = Vec::with_capacity(delegations.len());
    for task in delegations {
        let open = matches!(
            task.status,
            DelegationStatus::Queued | DelegationStatus::Running
        );
        // An open task rests between turns: it works until its first answer
        // came back, and again while a turn runs in it.
        let unfinished = open
            && match (&task.reported_turn_id, &task.child_session_id) {
                (Some(_), Some(child)) => {
                    let events = SessionEventRepo::list_events_by_session(state, child)
                        .await
                        .map_err(text)?;
                    SessionProjection::fold(&events)
                        .and_then(|projection| projection.active_turn_id)
                        .is_some()
                }
                _ => true,
            };
        tasks.push(ChainTask {
            id: task.id.0,
            opened_in: task.parent_turn_id.map(|turn| turn.0),
            unfinished,
        });
    }
    Ok(tasks)
}
