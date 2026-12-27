//! The check-in on a computer without a window: each pull request that asks
//! for the person's review, issue assigned to them and turn with no sign of
//! life becomes a card of the team room (`dcc_tauri::check_ins`, the file
//! the phone's room reads), then wakes the agents that watch for it, within
//! their ceilings.

use std::path::Path;
use std::sync::Arc;

use chrono::Utc;
use dcc_core::domain::agent::ResidentAgent;
use dcc_core::domain::agent_news::{issue_prompt, stalled_prompt};
use dcc_core::domain::attention::SessionActivityInput;
use dcc_core::domain::session::SessionId;
use dcc_infra::db::SqliteSessionRepo;
use dcc_tauri::agent_triggers::Trigger;
use dcc_tauri::check_ins::{asked, stalled, CheckIn, CheckInKind, CheckIns, Running};
use dcc_tauri::commands::pr_hub_since::PullRequestHubReviewedOutput;

use super::super::agent_clock::with_triggers;
use super::super::ci_failing::watching;
use super::super::HttpBackend;
use super::{review, told, Unattended};
use crate::agent_reviews::AgentReview;

pub(super) async fn arrived(
    backend: &Arc<HttpBackend>,
    state: &Arc<Unattended>,
    found: &PullRequestHubReviewedOutput,
) {
    let now = Utc::now();
    let db_path = backend.workspace.db_path.clone();
    let running = tokio::task::spawn_blocking(move || running(&db_path))
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default();
    // Read from the file each time: the phone marks its cards there.
    let mut checks = CheckIns::load(Some(state.app_data.join("check-ins.json")));
    let cards = |kind, items: &[_]| items.iter().map(|item| asked(kind, item)).collect();
    let requested = checks.take(
        CheckInKind::ReviewRequested,
        cards(CheckInKind::ReviewRequested, &found.requested),
        now,
    );
    let issues = checks.take(
        CheckInKind::IssueAssigned,
        cards(CheckInKind::IssueAssigned, &found.issues),
        now,
    );
    let still = checks.take(CheckInKind::TaskStalled, stalled(&running, now), now);
    let reviews = found
        .requested
        .iter()
        .filter(|pr| {
            requested
                .iter()
                .any(|card| card.url.as_deref() == Some(&pr.url))
        })
        .map(|pr| AgentReview {
            url: pr.url.clone(),
            number: pr.number,
            repository: pr.repository.clone(),
            title: pr.title.clone(),
            author: pr.author.clone(),
            ..AgentReview::default()
        })
        .collect();
    review::by_trigger(backend, state, Trigger::ReviewRequested, reviews).await;
    for issue in &issues {
        let target = issue.url.clone().unwrap_or_else(|| issue.key.clone());
        for agent in waking(backend, Trigger::IssueAssigned, issue, &target).await {
            let (backend, prompt) = (backend.clone(), issue_prompt(issue));
            crate::runtime::spawn(async move { told::tell(&backend, &agent.id, prompt).await });
        }
    }
    for task in &still {
        let (Some(id), Some(project)) = (task.workspace_id.clone(), task.project_id.clone()) else {
            continue;
        };
        for agent in waking(backend, Trigger::TaskStalled, task, &id).await {
            let (backend, prompt) = (backend.clone(), stalled_prompt(task));
            let (id, project) = (id.clone(), project.clone());
            crate::runtime::spawn(async move {
                let asked = super::super::agent_task_ask::ask_in_task(
                    &backend, &agent, &id, &project, &prompt,
                );
                if let Err(error) = asked.await {
                    eprintln!("[DCC][unattended] stalled {id}: {error}");
                }
            });
        }
    }
}

/// The agents `trigger` wakes for `item`, each run recorded.
async fn waking(
    backend: &HttpBackend,
    trigger: Trigger,
    item: &CheckIn,
    target: &str,
) -> Vec<ResidentAgent> {
    let now = Utc::now();
    watching(backend, trigger)
        .await
        .unwrap_or_default()
        .into_iter()
        // Outside the agent's projects nothing wakes it.
        .filter(|agent| {
            item.project_id
                .as_deref()
                .is_none_or(|project| agent.works_in(project))
        })
        .filter(|agent| {
            with_triggers(backend, |triggers| {
                let mine = item
                    .repository()
                    .is_none_or(|name| !triggers.is_handed_over(&agent.id, trigger, name));
                let allowed = mine && triggers.check(&agent.id, trigger, target, now).is_ok();
                if allowed {
                    triggers.record(&agent.id, trigger, target, now);
                }
                allowed
            }) == Some(true)
        })
        .collect()
}

/// The tasks' turns at work, with their last sign of life. One waiting on
/// the person is not stalled.
fn running(db_path: &Path) -> Result<Vec<Running>, String> {
    let list = crate::task_list::read(db_path)?;
    let repo = SqliteSessionRepo::open_read_only(db_path).map_err(|error| error.to_string())?;
    let mut running = Vec::new();
    for task in &list.workspaces {
        for summary in list.sessions.get(&task.id.0).into_iter().flatten() {
            let activity = SessionActivityInput::from_summary(summary);
            if !activity.is_running() || activity.waiting_reason().is_some() {
                continue;
            }
            let session = summary.session.id.0.clone();
            running.push(Running {
                workspace_id: task.id.0.clone(),
                title: task.name.clone().unwrap_or_default(),
                project: list
                    .repositories
                    .iter()
                    .find(|repository| repository.project_id == task.project_id)
                    .map(|repository| {
                        repository
                            .display_name
                            .clone()
                            .unwrap_or_else(|| repository.name.clone())
                    })
                    .unwrap_or_default(),
                project_id: task.project_id.0.clone(),
                started_at: summary.last_turn_started_at.clone().unwrap_or_default(),
                last_event_at: repo
                    .last_event_at_sync(&SessionId(session.clone()))
                    .ok()
                    .flatten(),
                session_id: session,
            });
        }
    }
    Ok(running)
}
