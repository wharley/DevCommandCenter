//! The pull request reviews a machine's Reviewer ran by itself
//! (`TeamCare::reviews`), as the same jobs this computer's are
//! (`PrReviewJobs`): the team, its room and Pull Requests show them, and the
//! drafts of one that waits are opened and sent from here. A pull request is
//! known by its link: the machine's checkout is not this computer's.

use dcc_core::domain::agent_trigger::Trigger;
use dcc_server::agent_reviews::{AgentReview, ReviewStatus};
use gpui::App;
use serde_json::json;

use super::desktop_api::DesktopApi;
use super::machine_team::MachineTeam;
use super::pr_review_jobs::{JobStatus, PrReviewJob, PrReviewJobs};

/// `checkout#12`, as this computer's reviews are named.
pub(super) fn label(review: &AgentReview) -> String {
    let name = review.repository.rsplit('/').next().unwrap_or_default();
    format!("{name}#{}", review.number)
}

/// `review`, its agent already marked with `machine`.
fn job(machine: &str, review: &AgentReview) -> PrReviewJob {
    PrReviewJob {
        pr_id: review.url.clone(),
        machine: Some(machine.to_string()),
        label: label(review),
        title: review.title.clone(),
        status: match review.status {
            ReviewStatus::Running => JobStatus::Running,
            ReviewStatus::Done => JobStatus::Done,
            ReviewStatus::Failed => JobStatus::Failed,
        },
        response: review.response.clone(),
        error: review.error.clone(),
        // Its time, never one of this computer's counts.
        finished: review
            .finished_at
            .as_deref()
            .and_then(super::time::parse_ms)
            .map(|at| at as u64),
        seen: review.seen,
        finished_at: review.finished_at.clone(),
        trigger: review.trigger,
        started_at: Some(review.started_at.clone()),
        agent_id: Some(review.agent_id.clone()),
        sent: review.sent.clone(),
        not_sent: review.not_sent.clone(),
    }
}

/// The machines' reviews, as the task list just read them.
pub fn sync(teams: &[MachineTeam], cx: &mut App) {
    let jobs: Vec<PrReviewJob> = teams
        .iter()
        .filter_map(|team| Some((team, team.care.as_ref()?)))
        .flat_map(|(team, care)| care.reviews.iter().map(|review| job(&team.machine, review)))
        .collect();
    PrReviewJobs::set_there(cx, jobs);
}

/// Tells `machine` the person has been on the review of `url`; `settled`:
/// they sent it, or saw why it failed. Until it hears, its list says as
/// before, so a machine that is away tells again on the next look.
pub(super) fn looked(machine: &str, url: &str, settled: bool, cx: &mut App) {
    if cfg!(test) {
        return;
    }
    let (machine, url) = (machine.to_string(), url.to_string());
    cx.background_executor()
        .spawn(async move {
            let Some(api) = DesktopApi::load().map(|api| api.on_machine(&machine)) else {
                return;
            };
            let body = json!({ "url": url, "settled": settled });
            match api.post("/api/v1/agents/reviews/looked", &body) {
                Ok(_) => api.read_back(),
                Err(error) => eprintln!("[dcc-native] review of {url} not marked: {error}"),
            }
        })
        .detach();
}

/// What a trigger's card and notice are called; the ones an agent asked for
/// have none.
pub(super) fn told_as(review: &AgentReview) -> Trigger {
    review.trigger.unwrap_or(Trigger::ReviewRequested)
}
