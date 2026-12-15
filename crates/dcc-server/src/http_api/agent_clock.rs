//! The agents' clock, in the server: routines at their time, with or
//! without a screen (`docs/PLANO_MAQUINA_SEM_TELA`,
//! slice 4). It was two clocks in the native app, so nothing woke an agent
//! on a machine with no app, and on a Mac it now runs once, here, in the
//! process that hosts the server.
//!
//! What it learned from Kuvo's `kuvo-wake` and agentes.chat's routines
//! (ADR 0053):
//! - it sleeps until the next routine is due, at most a minute, instead of
//!   asking every minute;
//! - a routine is marked as run before it is sent, so one whose turn fails
//!   is not sent again every minute (one run per time, as both do).
//!
//! "Pausar todos" and the quiet hours hold a routine within its catch-up;
//! the brake skips it to its next time. The monthly limit is the turn's
//! own.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Local, Utc};
use dcc_core::domain::agent_routine::{routine_prompt, Routine};
use dcc_core::domain::team_room::RouteReason;
use dcc_infra::db::SqliteSessionRepo;
use dcc_tauri::agent_triggers::{AgentTriggers, Held, Trigger};
use tokio::sync::RwLock;

use super::mobile_room_send::{deliver, destination_of};
use super::room_feed::read_team;
use super::HttpBackend;
use crate::http_config::HttpConfig;

/// The longest the clock sleeps: a routine added meanwhile is seen within
/// it.
const LONGEST_SLEEP: Duration = Duration::from_secs(60);
const SHORTEST_SLEEP: Duration = Duration::from_secs(1);
/// How long to sleep until the soonest of `dues`, within the bounds.
fn sleep_until(now: DateTime<Utc>, dues: impl IntoIterator<Item = DateTime<Utc>>) -> Duration {
    dues.into_iter()
        .min()
        .map(|due| (due - now).to_std().unwrap_or(SHORTEST_SLEEP))
        .unwrap_or(LONGEST_SLEEP)
        .clamp(SHORTEST_SLEEP, LONGEST_SLEEP)
}

pub(crate) struct Clock {
    config: Arc<RwLock<HttpConfig>>,
    backend: Arc<HttpBackend>,
    triggers: Mutex<AgentTriggers>,
}

/// Starts the clock for the life of the process.
pub(crate) fn start(config: Arc<RwLock<HttpConfig>>, backend: Arc<HttpBackend>) {
    let triggers_file = backend
        .workspace
        .db_path
        .parent()
        .map(|dir| dir.join("agent-triggers.json"))
        .unwrap_or_else(|| PathBuf::from("agent-triggers.json"));
    let clock = Arc::new(Clock {
        config,
        backend,
        triggers: Mutex::new(AgentTriggers::load(triggers_file)),
    });
    let _ = clock.backend.agent_clock.set(clock.clone());
    crate::runtime::spawn(async move {
        loop {
            let wait = clock.clone().tick().await;
            tokio::time::sleep(wait).await;
        }
    });
}

impl Clock {
    /// Runs what is due and says how long to sleep.
    async fn tick(self: Arc<Self>) -> Duration {
        let now = Utc::now();
        if let Ok(mut triggers) = self.triggers.lock() {
            triggers.refresh();
        }
        let routines = self
            .backend
            .sessions
            .list_agent_routines()
            .unwrap_or_default();
        for routine in &routines {
            if routine.due(now.with_timezone(&Local)).is_some() {
                let _ = self.run_routine(routine, now);
            }
        }
        super::agent_watch_clock::tick(&self, now);
        let local = now.with_timezone(&Local);
        let dues = routines
            .iter()
            .filter_map(|routine| routine.next_run(local))
            .map(|at| at.with_timezone(&Utc));
        sleep_until(now, dues)
    }

    /// Whether the pause, the quiet hours or the brake hold `agent_id` now.
    pub(super) fn held(&self, agent_id: &str, now: DateTime<Utc>) -> Result<(), Held> {
        let triggers = self.triggers.lock().map_err(|_| Held::Paused)?;
        triggers
            .quiet_check(now)
            .and_then(|()| triggers.brake_check(agent_id))
    }

    /// Sends the routine now unless a hold keeps it, which it returns.
    fn run_routine(self: &Arc<Self>, routine: &Routine, now: DateTime<Utc>) -> Result<(), Held> {
        match self.held(&routine.agent_id, now) {
            // It waits, within its catch-up.
            Err(held @ (Held::Paused | Held::Quiet)) => return Err(held),
            // Braked: to its next time.
            Err(held) => {
                self.mark_ran(routine, now);
                return Err(held);
            }
            Ok(()) => {}
        }
        // Marked first: a turn that fails is not sent again every minute.
        self.mark_ran(routine, now);
        if let Ok(mut triggers) = self.triggers.lock() {
            triggers.record(&routine.agent_id, Trigger::Routine, &routine.id, now);
        }
        let clock = self.clone();
        let routine = routine.clone();
        crate::runtime::spawn(async move {
            if let Err(error) = clock
                .send_home(&routine.agent_id, routine_prompt(&routine))
                .await
            {
                eprintln!("[DCC][agents] routine {}: {error}", routine.id);
            }
        });
        Ok(())
    }

    pub(super) fn sessions(&self) -> &dcc_tauri::state::SessionCommandState {
        &self.backend.sessions
    }

    /// A run of `trigger` for `agent_id`, counted in the brake.
    pub(super) fn record(&self, agent_id: &str, trigger: Trigger, target: &str, now: DateTime<Utc>) {
        if let Ok(mut triggers) = self.triggers.lock() {
            triggers.record(agent_id, trigger, target, now);
        }
    }

    fn mark_ran(&self, routine: &Routine, now: DateTime<Utc>) {
        let at = now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        if let Err(error) =
            self.backend
                .sessions
                .mark_agent_routine_ran(&routine.agent_id, &routine.id, &at)
        {
            eprintln!("[DCC][agents] routine {}: {error}", routine.id);
        }
    }

    /// Wakes `agent_id` in its own conversation, or a new one; queued when
    /// that conversation is busy.
    pub(super) async fn send_home(&self, agent_id: &str, prompt: String) -> Result<(), String> {
        let db_path = self.backend.workspace.db_path.clone();
        let agent = agent_id.to_string();
        let to = tokio::task::spawn_blocking(move || {
            let repo =
                SqliteSessionRepo::open_read_only(&db_path).map_err(|error| error.to_string())?;
            let team = read_team(&repo)?;
            let Some(agent) = team.agents.iter().find(|candidate| candidate.id == agent) else {
                return Ok(None);
            };
            let session = team.conversation(&agent.id);
            Ok::<_, String>(Some(destination_of(
                &team,
                agent,
                RouteReason::Default,
                session,
            )))
        })
        .await
        .map_err(|error| error.to_string())??;
        let Some(to) = to else {
            return Err("the agent is gone".to_string());
        };
        deliver(self.config.clone(), &self.backend, &to, &prompt, None)
            .await
            .map(|_| ())
            .map_err(|error| error.message().to_string())
    }
}

/// Runs `change` on the triggers' state, caught up with the file: the
/// clock's own copy when it runs, else one read now.
pub(super) fn with_triggers<T>(
    backend: &HttpBackend,
    change: impl FnOnce(&mut AgentTriggers) -> T,
) -> Option<T> {
    if let Some(clock) = backend.agent_clock.get() {
        let mut triggers = clock.triggers.lock().ok()?;
        triggers.refresh();
        return Some(change(&mut triggers));
    }
    let dir = backend.workspace.db_path.parent()?;
    Some(change(&mut AgentTriggers::load(
        dir.join("agent-triggers.json"),
    )))
}

/// The person talked to `agent_id` (from the phone's room, or any client
/// through the server): its brake starts over, as the app's own room does.
pub(super) fn attended(backend: &HttpBackend, agent_id: &str) {
    let now = Utc::now();
    if let Some(clock) = backend.agent_clock.get() {
        if let Ok(mut triggers) = clock.triggers.lock() {
            triggers.attend(agent_id, now);
        }
        return;
    }
    if let Some(dir) = backend.workspace.db_path.parent() {
        AgentTriggers::load(dir.join("agent-triggers.json")).attend(agent_id, now);
    }
}

/// What a hold is called in an answer.
fn held_name(held: Held) -> &'static str {
    match held {
        Held::Off => "off",
        Held::Paused => "paused",
        Held::Quiet => "quiet",
        Held::Unattended => "unattended",
        Held::DailyLimit => "dailyLimit",
        Held::TargetLimit => "targetLimit",
    }
}

fn the_clock(backend: &HttpBackend) -> Result<Arc<Clock>, super::HttpApiError> {
    backend.agent_clock.get().cloned().ok_or_else(|| {
        super::HttpApiError::ServiceUnavailable("the agents' clock is not running".into())
    })
}

fn started(result: Result<(), Held>) -> axum::Json<serde_json::Value> {
    axum::Json(match result {
        Ok(()) => serde_json::json!({ "started": true }),
        Err(held) => serde_json::json!({ "started": false, "held": held_name(held) }),
    })
}

/// "Rodar agora": the routine now, whatever its time; the pause, the quiet
/// hours and the brake still hold it.
pub(super) async fn run_routine_now(
    axum::extract::State(backend): axum::extract::State<Arc<HttpBackend>>,
    axum::extract::Path((agent_id, routine_id)): axum::extract::Path<(String, String)>,
) -> Result<axum::Json<serde_json::Value>, super::HttpApiError> {
    let clock = the_clock(&backend)?;
    let routine = backend
        .sessions
        .list_agent_routines()
        .map_err(|error| super::HttpApiError::internal(error.to_string()))?
        .into_iter()
        .find(|routine| routine.agent_id == agent_id.trim() && routine.id == routine_id.trim())
        .ok_or_else(|| super::HttpApiError::not_found("routine not found"))?;
    Ok(started(clock.run_routine(&routine, Utc::now())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn the_clock_sleeps_until_the_soonest_within_a_minute() {
        let now = at("2026-11-18T10:00:00Z");
        assert_eq!(sleep_until(now, []), LONGEST_SLEEP);
        assert_eq!(
            sleep_until(
                now,
                [at("2026-11-18T10:00:20Z"), at("2026-11-18T10:05:00Z")]
            ),
            Duration::from_secs(20)
        );
        assert_eq!(
            sleep_until(now, [at("2026-11-18T12:00:00Z")]),
            LONGEST_SLEEP
        );
        // Overdue: right away, not in a tight loop.
        assert_eq!(
            sleep_until(now, [at("2026-11-18T09:00:00Z")]),
            SHORTEST_SLEEP
        );
    }
}
