//! Pull request reviews the built-in reviewer runs from the hub
//! (`pr-review-jobs.ts`). Someone else's pull request has no task or
//! session to hold the work, so the job lives here, outside any screen: it
//! keeps running and keeps its answer when the person leaves the pull
//! request. In memory only; quitting the app drops it. Also a pull request asked
//! to open from elsewhere.

use dcc_core::domain::agent_trigger::Trigger;
use gpui::{App, Global};

use super::agents::{AgentRecord, REVIEWER_PRESET};
use super::pr_hub::Item;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobStatus {
    Running,
    Done,
    Failed,
}

/// `PrReviewJob`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrReviewJob {
    /// The hub's id for it; a machine's, its link.
    pub pr_id: String,
    /// The machine whose Reviewer ran it (`machine_reviews`); none: here.
    pub machine: Option<String>,
    /// `repository#number`
    pub label: String,
    pub title: String,
    pub status: JobStatus,
    /// The agent's raw answer; the code tab reads it against the patches.
    pub response: Option<String>,
    pub error: Option<String>,
    /// Which finish this is, to apply each one once.
    pub finished: Option<u64>,
    /// The person has been on the pull request's code tab since it finished.
    pub seen: bool,
    /// When it finished (RFC 3339), for the team room's inbox.
    pub finished_at: Option<String>,
    /// The Reviewer's trigger that started it; none: the person.
    pub trigger: Option<Trigger>,
    /// When it started (RFC 3339): the team room shows it working from then.
    pub started_at: Option<String>,
    /// The agent that asked for it (`dcc_review_pull_request`); none: the
    /// Reviewer, from the hub or its trigger.
    pub agent_id: Option<String>,
    /// DCC sent it for the agent (`agent_auto_send`): nothing waits in
    /// Pull Requests.
    pub sent: Option<super::agent_auto_send::SentReview>,
    /// It was to go by itself and did not, and why: its drafts wait in
    /// Pull Requests.
    pub not_sent: Option<super::agent_auto_send::NotSent>,
}

impl PrReviewJob {
    /// A finished answer nobody looked at yet.
    pub fn unread(&self) -> bool {
        self.status == JobStatus::Done && !self.seen
    }

    /// Whether `agent` is at it: the one that asked, else the Reviewer.
    pub fn is_of(&self, agent: &AgentRecord) -> bool {
        match &self.agent_id {
            Some(id) => *id == agent.id,
            None => {
                agent.preset.as_deref() == Some(REVIEWER_PRESET)
                    && super::agent_place::machine_of(&agent.id).is_none()
            }
        }
    }
}

#[derive(Default)]
pub struct PrReviewJobs {
    /// This computer's.
    pub jobs: Vec<PrReviewJob>,
    /// The machines', as last read.
    there: Vec<PrReviewJob>,
    finishes: u64,
    /// `requestOpenPullRequest`, taken by the hub once it shows.
    pending_open: Option<String>,
}

impl Global for PrReviewJobs {}

impl PrReviewJobs {
    pub fn get(cx: &App) -> Option<&Self> {
        cx.try_global::<Self>()
    }

    pub fn job(cx: &App, pr_id: &str) -> Option<PrReviewJob> {
        Self::get(cx)?
            .every()
            .find(|job| job.pr_id == pr_id)
            .cloned()
    }

    /// The review of `item`, whichever computer ran it.
    pub fn job_of(cx: &App, item: &Item) -> Option<PrReviewJob> {
        Self::get(cx)?
            .every()
            .find(|job| job.pr_id == item.id || (!item.url.is_empty() && job.pr_id == item.url))
            .cloned()
    }

    /// Every computer's, this one's first.
    pub fn every(&self) -> impl Iterator<Item = &PrReviewJob> {
        self.jobs.iter().chain(&self.there)
    }

    pub fn all(cx: &App) -> Vec<PrReviewJob> {
        Self::get(cx)
            .map(|jobs| jobs.every().cloned().collect())
            .unwrap_or_default()
    }

    /// The machines', as just read.
    pub fn set_there(cx: &mut App, there: Vec<PrReviewJob>) {
        let known = Self::get(cx).map_or(&[][..], |jobs| jobs.there.as_slice());
        if known != there {
            cx.default_global::<Self>().there = there;
        }
    }

    /// The machine that ran the review of `pr_id`, when it was one.
    fn machine_of(cx: &App, pr_id: &str) -> Option<String> {
        Self::get(cx)?
            .there
            .iter()
            .find(|job| job.pr_id == pr_id)?
            .machine
            .clone()
    }

    /// `startPrReviewJob`: false when one already runs for it.
    pub fn start(cx: &mut App, pr_id: &str, label: String, title: String) -> bool {
        let jobs = cx.default_global::<Self>();
        if jobs
            .jobs
            .iter()
            .any(|job| job.pr_id == pr_id && job.status == JobStatus::Running)
        {
            return false;
        }
        jobs.jobs.retain(|job| job.pr_id != pr_id);
        jobs.jobs.insert(
            0,
            PrReviewJob {
                pr_id: pr_id.to_string(),
                machine: None,
                label,
                title,
                status: JobStatus::Running,
                response: None,
                error: None,
                finished: None,
                seen: false,
                finished_at: None,
                trigger: None,
                started_at: Some(chrono::Utc::now().to_rfc3339()),
                agent_id: None,
                sent: None,
                not_sent: None,
            },
        );
        true
    }

    pub fn finish(cx: &mut App, pr_id: &str, result: Result<String, String>) {
        let jobs = cx.default_global::<Self>();
        jobs.finishes += 1;
        let finished = jobs.finishes;
        if let Some(job) = jobs.jobs.iter_mut().find(|job| job.pr_id == pr_id) {
            match result {
                Ok(response) => {
                    job.status = JobStatus::Done;
                    job.response = Some(response);
                }
                Err(error) => {
                    job.status = JobStatus::Failed;
                    job.error = Some(error);
                }
            }
            job.finished = Some(finished);
            job.finished_at = Some(chrono::Utc::now().to_rfc3339());
        }
        // No longer at work: nothing to start again if the app quits.
        super::pr_reviews_running::remove(pr_id);
    }

    /// The job of `pr_id` was started by the Reviewer's `trigger`.
    pub fn started_by_trigger(cx: &mut App, pr_id: &str, trigger: Trigger) {
        if let Some(job) = cx
            .default_global::<Self>()
            .jobs
            .iter_mut()
            .find(|job| job.pr_id == pr_id)
        {
            job.trigger = Some(trigger);
        }
    }

    /// The title of a job started from a link, once read.
    pub fn named(cx: &mut App, pr_id: &str, title: String) {
        let jobs = &mut cx.default_global::<Self>().jobs;
        if let Some(job) = jobs.iter_mut().find(|job| job.pr_id == pr_id) {
            job.title = title;
        }
    }

    /// The job of `pr_id` was asked for by `agent_id` from its conversation.
    pub fn asked_by(cx: &mut App, pr_id: &str, agent_id: &str) {
        if let Some(job) = cx
            .default_global::<Self>()
            .jobs
            .iter_mut()
            .find(|job| job.pr_id == pr_id)
        {
            job.agent_id = Some(agent_id.to_string());
        }
    }

    /// The review of `pr_id` was sent for the agent.
    pub fn sent(cx: &mut App, pr_id: &str, sent: super::agent_auto_send::SentReview) {
        if let Some(job) = cx
            .default_global::<Self>()
            .jobs
            .iter_mut()
            .find(|job| job.pr_id == pr_id)
        {
            job.sent = Some(sent);
        }
    }

    /// The review of `pr_id` was to be sent for the agent and was not.
    pub fn not_sent(cx: &mut App, pr_id: &str, why: super::agent_auto_send::NotSent) {
        if let Some(job) = cx
            .default_global::<Self>()
            .jobs
            .iter_mut()
            .find(|job| job.pr_id == pr_id)
        {
            job.not_sent = Some(why);
        }
    }

    /// `markPrReviewJobSeen`
    pub fn mark_seen(cx: &mut App, pr_id: &str) {
        let unseen = Self::get(cx).is_some_and(|jobs| {
            jobs.every()
                .any(|job| job.pr_id == pr_id && job.status != JobStatus::Running && !job.seen)
        });
        if unseen {
            let jobs = cx.global_mut::<Self>();
            for job in jobs.jobs.iter_mut().chain(&mut jobs.there) {
                job.seen |= job.pr_id == pr_id;
            }
            if let Some(machine) = Self::machine_of(cx, pr_id) {
                super::machine_reviews::looked(&machine, pr_id, false, cx);
            }
        }
    }

    /// `dismissPrReviewJob`: the review was sent, or failed.
    pub fn dismiss(cx: &mut App, pr_id: &str) {
        super::pr_reviews_running::remove(pr_id);
        if let Some(machine) = Self::machine_of(cx, pr_id) {
            cx.global_mut::<Self>()
                .there
                .retain(|job| job.pr_id != pr_id);
            super::machine_reviews::looked(&machine, pr_id, true, cx);
        }
        if Self::get(cx).is_some_and(|jobs| jobs.jobs.iter().any(|job| job.pr_id == pr_id)) {
            cx.global_mut::<Self>()
                .jobs
                .retain(|job| job.pr_id != pr_id);
        }
    }

    /// The same, whichever computer ran the review of `item`.
    pub fn dismiss_of(cx: &mut App, item: &Item) {
        if let Some(job) = Self::job_of(cx, item) {
            Self::dismiss(cx, &job.pr_id);
        }
    }

    pub fn request_open(cx: &mut App, pr_id: &str) {
        cx.default_global::<Self>().pending_open = Some(pr_id.to_string());
    }

    pub fn take_pending_open(cx: &mut App) -> Option<String> {
        Self::get(cx)?.pending_open.as_ref()?;
        cx.global_mut::<Self>().pending_open.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn a_job_runs_once_finishes_and_is_seen(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            assert!(PrReviewJobs::start(
                cx,
                "pr-1",
                "acme#1".into(),
                "Fix".into()
            ));
            assert!(!PrReviewJobs::start(
                cx,
                "pr-1",
                "acme#1".into(),
                "Fix".into()
            ));
            PrReviewJobs::named(cx, "pr-1", "Fix login".into());
            PrReviewJobs::finish(cx, "pr-1", Ok("{}".into()));
            let job = PrReviewJobs::job(cx, "pr-1").unwrap();
            assert_eq!(job.title, "Fix login");
            assert_eq!(
                (job.status, job.finished, job.unread()),
                (JobStatus::Done, Some(1), true)
            );
            PrReviewJobs::mark_seen(cx, "pr-1");
            assert!(!PrReviewJobs::job(cx, "pr-1").unwrap().unread());
            // A new run replaces the finished one.
            assert!(PrReviewJobs::start(
                cx,
                "pr-1",
                "acme#1".into(),
                "Fix".into()
            ));
            PrReviewJobs::finish(cx, "pr-1", Err("boom".into()));
            assert_eq!(PrReviewJobs::job(cx, "pr-1").unwrap().finished, Some(2));
            PrReviewJobs::dismiss(cx, "pr-1");
            assert!(PrReviewJobs::job(cx, "pr-1").is_none());
            PrReviewJobs::request_open(cx, "pr-3");
            assert_eq!(PrReviewJobs::take_pending_open(cx).as_deref(), Some("pr-3"));
            assert_eq!(PrReviewJobs::take_pending_open(cx), None);
        });
    }
}
