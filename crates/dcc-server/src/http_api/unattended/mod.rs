//! What the app's window does for the agents, on a computer without one: a
//! machine nobody sits at reviews the pull requests its Reviewer watches,
//! runs the reviews its agents asked for, wakes them for issues and stalled
//! tasks, sends the tasks they finished where the person granted it, and
//! tells them when the work reached the main branch. The same rules as the
//! window's (`dcc_core::domain::{pr_review, task_delivery, agent_news}`,
//! `dcc_tauri::{check_ins, task_shipped}`) and the same grants
//! (`agent-triggers.json`); a computer with the app open never runs this.
//!
//! No `gh` of its own to notice anything: the pull requests' search
//! (`pr_watch`) brings what changed, and a turn that ends brings the rest.
//! What was handled is written down before it is acted on (`marks`), so a
//! restart neither loses nor repeats it.

mod check_in;
mod deliver;
mod marks;
mod merged;
mod requests;
mod review;
mod rules;
mod told;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dcc_core::ports::CoreEvent;
use dcc_tauri::commands::pr_hub_since::PullRequestHubReviewedOutput;
use tokio::sync::broadcast::error::RecvError;

use super::{HttpBackend, HttpStreamPayload};
use crate::agent_reviews::AgentReviews;
use marks::Marks;

/// Once the server settled.
const SETTLE: Duration = Duration::from_secs(15);
/// From a turn's end until what it left is looked at: the delegation is
/// settled by then.
const AFTER_TURN: Duration = Duration::from_secs(3);
const EVERY: Duration = Duration::from_secs(60);

/// What this computer keeps while it works alone.
pub(crate) struct Unattended {
    app_data: PathBuf,
    marks: Mutex<Marks>,
    reviews: Mutex<AgentReviews>,
    /// Whose searches these are, from the latest one.
    viewers: Mutex<Vec<String>>,
    deliveries: deliver::Sending,
    /// One look at a time: a search and a turn's end may come together.
    looking: tokio::sync::Mutex<()>,
}

impl Unattended {
    fn load(app_data: PathBuf) -> Self {
        Self {
            marks: Mutex::new(Marks::load(&app_data)),
            reviews: Mutex::new(AgentReviews::load(&app_data)),
            viewers: Mutex::default(),
            deliveries: deliver::Sending::default(),
            looking: tokio::sync::Mutex::default(),
            app_data,
        }
    }

    fn marks<T>(&self, change: impl FnOnce(&mut Marks) -> T) -> T {
        let mut marks = self.marks.lock().unwrap_or_else(|held| held.into_inner());
        change(&mut marks)
    }

    fn reviews<T>(&self, change: impl FnOnce(&mut AgentReviews) -> T) -> T {
        let mut reviews = self.reviews.lock().unwrap_or_else(|held| held.into_inner());
        change(&mut reviews)
    }

    /// The person has been on the review of `url`; `settled`: it is over.
    pub(super) fn looked(&self, url: &str, settled: bool) {
        let now = chrono::Utc::now();
        self.reviews(|reviews| {
            if settled {
                reviews.forget_ended(url, now)
            } else {
                reviews.mark_seen(url, now)
            }
        });
    }

    fn viewer(&self) -> Option<String> {
        self.viewers.lock().ok()?.first().cloned()
    }
}

/// Starts it for the life of the process; only where no window does it.
pub(crate) fn start(backend: Arc<HttpBackend>) {
    let Some(app_data) = backend.workspace.db_path.parent() else {
        return;
    };
    let state = Arc::new(Unattended::load(app_data.to_path_buf()));
    if backend.unattended.set(state.clone()).is_err() {
        return;
    }
    let mut events = backend.events.subscribe();
    crate::runtime::spawn(async move {
        tokio::time::sleep(SETTLE).await;
        review::resume(&backend, &state).await;
        look(&backend, &state).await;
        let mut minute = tokio::time::interval(EVERY);
        minute.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // A turn ended since the last minute's look.
        let mut moved = false;
        loop {
            tokio::select! {
                _ = minute.tick() => {
                    requests::run(&backend, &state).await;
                    if std::mem::take(&mut moved) {
                        look(&backend, &state).await;
                    }
                }
                event = events.recv() => match event {
                    Ok(item) if ended_turn(&item.payload) => {
                        moved = true;
                        tokio::time::sleep(AFTER_TURN).await;
                        requests::run(&backend, &state).await;
                        look(&backend, &state).await;
                    }
                    Ok(_) => {}
                    // Too much at once: one may have been among them.
                    Err(RecvError::Lagged(_)) => moved = true,
                    Err(RecvError::Closed) => return,
                },
            }
        }
    });
}

fn ended_turn(payload: &HttpStreamPayload) -> bool {
    matches!(
        payload,
        HttpStreamPayload::Core(CoreEvent::SessionTurnCompleted { .. })
    )
}

/// Looks at the tasks as they stand: the project's rules on the turns that
/// ended, then what may be sent.
async fn look(backend: &Arc<HttpBackend>, state: &Arc<Unattended>) {
    let _one = state.looking.lock().await;
    look_now(backend, state).await;
}

async fn look_now(backend: &Arc<HttpBackend>, state: &Arc<Unattended>) {
    let db_path = backend.workspace.db_path.clone();
    let list = match tokio::task::spawn_blocking(move || crate::task_list::read(&db_path)).await {
        Ok(Ok(list)) => list,
        Ok(Err(error)) => return eprintln!("[DCC][unattended] tasks unreadable: {error}"),
        Err(error) => return eprintln!("[DCC][unattended] {error}"),
    };
    rules::check(backend, state, &list).await;
    deliver::due(backend, state, &list).await;
}

/// The pull requests' search came back.
pub(super) async fn react(backend: &Arc<HttpBackend>, found: &PullRequestHubReviewedOutput) {
    let Some(state) = backend.unattended.get().cloned() else {
        return;
    };
    let _one = state.looking.lock().await;
    if let Ok(mut viewers) = state.viewers.lock() {
        if !found.viewers.is_empty() {
            viewers.clone_from(&found.viewers);
        }
    }
    review::updated(backend, &state, &found.items).await;
    check_in::arrived(backend, &state, found).await;
    merged::arrived(backend, &state, &found.own).await;
    // What could not be read the last time.
    look_now(backend, &state).await;
}

#[cfg(test)]
mod tests;
