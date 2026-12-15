//! The clock's side for agents' watches (`dcc_core::domain::agent_watch`):
//! each minute, the watches that are due are checked off the async threads,
//! one at a time; the agent's conversation is woken only when one changed,
//! or a check-back's time came. The pause, the quiet hours and the brake
//! hold them (they are checked again once those end); a watch on a pull
//! request ends by itself once the change it wakes for is the PR merged or
//! closed.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use dcc_core::domain::agent_trigger::Trigger;
use dcc_core::domain::agent_watch::{
    check_back_expired, decide, due, wake_prompt, AgentWatch, WatchTarget,
};

use super::agent_clock::Clock;

/// One round at a time: a slow `gh` never piles rounds up.
static CHECKING: AtomicBool = AtomicBool::new(false);

/// Starts a round of the due watches unless one is still going.
pub(super) fn tick(clock: &Arc<Clock>, now: DateTime<Utc>) {
    let watches = clock.sessions().list_agent_watches().unwrap_or_default();
    let due: Vec<AgentWatch> = watches.into_iter().filter(|watch| due(watch, now)).collect();
    if due.is_empty() || CHECKING.swap(true, Ordering::AcqRel) {
        return;
    }
    let clock = clock.clone();
    crate::runtime::spawn(async move {
        for watch in due {
            check(&clock, watch).await;
        }
        CHECKING.store(false, Ordering::Release);
    });
}

async fn check(clock: &Arc<Clock>, watch: AgentWatch) {
    let now = Utc::now();
    let sessions = clock.sessions();
    if let WatchTarget::CheckBack { .. } = watch.target {
        // Held past its grace (the app was closed, or paused): dropped.
        if check_back_expired(&watch, now) {
            let _ = sessions.delete_agent_watch(&watch.agent_id, &watch.id);
            return;
        }
        if clock.held(&watch.agent_id, now).is_err() {
            return;
        }
        let _ = sessions.delete_agent_watch(&watch.agent_id, &watch.id);
        wake(clock, &watch, now).await;
        return;
    }
    if clock.held(&watch.agent_id, now).is_err() {
        return;
    }
    let Ok(Some(agent)) = sessions.resident_agent(&watch.agent_id) else {
        return;
    };
    let db_path = sessions.database_file().to_path_buf();
    let target = watch.target.clone();
    let observation = tokio::task::spawn_blocking(move || {
        crate::watch_probes::observe(&db_path, &agent.projects, &target)
    })
    .await;
    let Ok(observation) = observation else {
        return;
    };
    let (woke, state) = decide(&watch.state, observation, Utc::now());
    if !sessions
        .save_agent_watch_state(&watch.id, &state)
        .unwrap_or(false)
    {
        // Removed while it was being checked.
        return;
    }
    if !woke {
        return;
    }
    let watch = AgentWatch { state, ..watch };
    let finished = matches!(watch.target, WatchTarget::PrChecks { .. })
        && watch
            .state
            .value
            .as_ref()
            .and_then(|value| value.get("pr"))
            .is_some_and(|pr| pr == "merged" || pr == "closed");
    if finished {
        let _ = sessions.delete_agent_watch(&watch.agent_id, &watch.id);
    }
    wake(clock, &watch, now).await;
}

async fn wake(clock: &Arc<Clock>, watch: &AgentWatch, now: DateTime<Utc>) {
    clock.record(&watch.agent_id, Trigger::Watch, &watch.id, now);
    if let Err(error) = clock.send_home(&watch.agent_id, wake_prompt(watch)).await {
        eprintln!("[DCC][agents] watch {}: {error}", watch.id);
    }
}
