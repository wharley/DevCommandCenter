//! The pull request reviews a computer without a window ran, kept in a file
//! (`agent-reviews.json`): the ones at work, to start again once what a
//! restart cut short, and the ones that ended, for the paired computer to
//! show with its own — the drafts of one that waits for the person's
//! "Enviar" among them.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, Utc};
use dcc_core::domain::agent_trigger::Trigger;
use dcc_core::domain::pr_review::send::{NotSent, SentReview};
use serde::{Deserialize, Serialize};

/// Ended reviews are kept this long, and at most this many.
const KEEP_DAYS: i64 = 7;
const KEEP: usize = 50;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReviewStatus {
    #[default]
    Running,
    Done,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentReview {
    pub url: String,
    pub number: u32,
    /// `owner/name`
    pub repository: String,
    pub title: String,
    pub author: Option<String>,
    pub agent_id: String,
    /// What started it; none: an agent asked for it from its conversation.
    pub trigger: Option<Trigger>,
    pub status: ReviewStatus,
    pub started_at: String,
    pub finished_at: Option<String>,
    /// Started again after a restart cut it short: not a second time.
    pub resumed: bool,
    /// The agent's answer, while its drafts wait for the person.
    pub response: Option<String>,
    pub error: Option<String>,
    pub sent: Option<SentReview>,
    pub not_sent: Option<NotSent>,
    /// The person has been on it since it ended.
    pub seen: bool,
}

/// What became of a review.
pub enum Ended {
    /// Merged or closed meanwhile, or nothing left to review: no trace.
    Dropped,
    Failed(String),
    Written {
        response: String,
        sent: Option<Result<SentReview, NotSent>>,
    },
}

pub struct AgentReviews {
    path: PathBuf,
    list: Vec<AgentReview>,
}

fn file(app_data: &Path) -> PathBuf {
    app_data.join("agent-reviews.json")
}

/// The reviews of the DCC whose data folder is `app_data`, newest first.
pub fn read(app_data: &Path) -> Vec<AgentReview> {
    std::fs::read_to_string(file(app_data))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

impl AgentReviews {
    pub fn load(app_data: &Path) -> Self {
        Self {
            path: file(app_data),
            list: read(app_data),
        }
    }

    fn save(&mut self, now: DateTime<Utc>) {
        let old = |at: &str| {
            DateTime::parse_from_rfc3339(at)
                .map(|at| now - at.with_timezone(&Utc) > Duration::days(KEEP_DAYS))
                .unwrap_or(true)
        };
        self.list
            .retain(|review| !review.finished_at.as_deref().is_some_and(old));
        let mut ended = 0;
        self.list.retain(|review| {
            ended += usize::from(review.finished_at.is_some());
            review.finished_at.is_none() || ended <= KEEP
        });
        crate::json_file::write(&self.path, &self.list);
    }

    /// The reviews at work, as a restart finds them.
    pub fn running(&self) -> Vec<AgentReview> {
        self.list
            .iter()
            .filter(|review| review.status == ReviewStatus::Running)
            .cloned()
            .collect()
    }

    /// False when that pull request is already under review.
    pub fn start(&mut self, review: AgentReview, now: DateTime<Utc>) -> bool {
        let at_work =
            |known: &AgentReview| known.url == review.url && known.status == ReviewStatus::Running;
        if self.list.iter().any(at_work) {
            return false;
        }
        self.list.retain(|known| known.url != review.url);
        self.list.insert(0, review);
        self.save(now);
        true
    }

    /// Before starting it again: what stays is only what the start writes.
    pub fn forget(&mut self, url: &str, now: DateTime<Utc>) {
        self.list.retain(|review| review.url != url);
        self.save(now);
    }

    /// The person is done with it; one at work goes on.
    pub fn forget_ended(&mut self, url: &str, now: DateTime<Utc>) {
        self.list
            .retain(|review| review.url != url || review.status == ReviewStatus::Running);
        self.save(now);
    }

    pub fn end(&mut self, url: &str, ended: Ended, now: DateTime<Utc>) {
        let Some(review) = self.list.iter_mut().find(|review| review.url == url) else {
            return;
        };
        review.finished_at = Some(now.to_rfc3339());
        match ended {
            Ended::Dropped => return self.forget(url, now),
            Ended::Failed(error) => {
                review.status = ReviewStatus::Failed;
                review.error = Some(error);
            }
            Ended::Written { response, sent } => {
                review.status = ReviewStatus::Done;
                match sent {
                    Some(Ok(sent)) => review.sent = Some(sent),
                    other => {
                        review.response = Some(response);
                        review.not_sent = other.and_then(Result::err);
                    }
                }
            }
        }
        self.save(now);
    }

    /// The title of one asked for by its link, once read.
    pub fn named(&mut self, url: &str, title: &str, now: DateTime<Utc>) {
        let at = |review: &&mut AgentReview| review.url == url && review.title.is_empty();
        if let Some(review) = self.list.iter_mut().find(at) {
            review.title = title.to_string();
            self.save(now);
        }
    }

    /// The person has been on it, wherever they are.
    pub fn mark_seen(&mut self, url: &str, now: DateTime<Utc>) {
        if let Some(review) = self.list.iter_mut().find(|review| review.url == url) {
            review.seen = true;
        }
        self.save(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc)
    }

    fn review(url: &str) -> AgentReview {
        AgentReview {
            url: url.into(),
            started_at: "2026-12-27T10:00:00Z".into(),
            ..AgentReview::default()
        }
    }

    #[test]
    fn a_review_runs_once_ends_and_is_kept_for_a_week() {
        let dir = tempfile::tempdir().unwrap();
        let now = at("2026-12-27T10:00:00Z");
        let mut reviews = AgentReviews::load(dir.path());
        assert!(reviews.start(review("u/1"), now));
        assert!(!reviews.start(review("u/1"), now), "already at it");
        // A restart in the middle finds it.
        let mut again = AgentReviews::load(dir.path());
        assert_eq!(again.running().len(), 1);
        again.end(
            "u/1",
            Ended::Written {
                response: "{}".into(),
                sent: None,
            },
            now,
        );
        let kept = read(dir.path());
        assert_eq!(kept[0].status, ReviewStatus::Done);
        assert_eq!(kept[0].response.as_deref(), Some("{}"), "it waits");
        assert!(again.running().is_empty());
        again.mark_seen("u/1", now);
        assert!(read(dir.path())[0].seen);
        // Another one, days later: the old one goes.
        assert!(again.start(review("u/2"), at("2027-01-05T10:00:00Z")));
        assert_eq!(read(dir.path()).len(), 1);
    }

    #[test]
    fn one_asked_for_by_its_link_takes_the_title_once_read() {
        let dir = tempfile::tempdir().unwrap();
        let now = at("2026-12-27T10:00:00Z");
        let mut reviews = AgentReviews::load(dir.path());
        reviews.start(review("u/1"), now);
        reviews.named("u/1", "Desconto", now);
        assert_eq!(read(dir.path())[0].title, "Desconto");
        // One the search already named keeps its name.
        reviews.named("u/1", "Outro", now);
        assert_eq!(read(dir.path())[0].title, "Desconto");
    }

    #[test]
    fn a_review_that_went_keeps_what_went_and_not_the_answer() {
        let dir = tempfile::tempdir().unwrap();
        let now = at("2026-12-27T10:00:00Z");
        let mut reviews = AgentReviews::load(dir.path());
        let written = |sent| Ended::Written {
            response: "{}".into(),
            sent: Some(sent),
        };
        reviews.start(review("u/1"), now);
        let sent = SentReview {
            event: Default::default(),
            comments: 2,
            warning: None,
        };
        reviews.end("u/1", written(Ok(sent.clone())), now);
        reviews.start(review("u/2"), now);
        reviews.end("u/2", written(Err(NotSent::AlreadyReviewed)), now);
        reviews.start(review("u/3"), now);
        reviews.end("u/3", Ended::Dropped, now);
        let kept = read(dir.path());
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].not_sent, Some(NotSent::AlreadyReviewed));
        assert_eq!(
            (kept[1].sent.as_ref(), kept[1].response.as_ref()),
            (Some(&sent), None)
        );
    }

    #[test]
    fn what_the_person_is_done_with_goes_and_one_at_work_stays() {
        let dir = tempfile::tempdir().unwrap();
        let now = at("2026-12-27T10:00:00Z");
        let mut reviews = AgentReviews::load(dir.path());
        reviews.start(review("u/1"), now);
        reviews.forget_ended("u/1", now);
        assert_eq!(read(dir.path()).len(), 1);
        reviews.end("u/1", Ended::Failed("sem rede".into()), now);
        reviews.forget_ended("u/1", now);
        assert!(read(dir.path()).is_empty());
    }
}
