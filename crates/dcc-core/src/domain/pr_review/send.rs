//! Sending a review without asking, where the person granted it
//! (`agent_triggers::auto_send`): what of it goes, and what became of it.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::agent::parse_review;
use super::code::{can_submit, event_blocked, DraftComment, ReviewEvent, SubmitResult};
use super::follow_up::drop_repeats;
use super::hub::{Detail, Item};
use super::since::last_review;
use super::verdict::Verdict;

/// How far the agent goes with a review by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReviewSend {
    /// Its drafts wait in Pull Requests, as always.
    #[default]
    Ask,
    /// Its comments and summary go; approving or asking for changes stays
    /// the person's.
    Comment,
    /// Its comments go with its decision, where the forge allows one.
    Decide,
}

impl ReviewSend {
    pub const ALL: [ReviewSend; 3] = [Self::Ask, Self::Comment, Self::Decide];

    /// `agents.autoSend.review.<key>`
    pub fn key(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Comment => "comment",
            Self::Decide => "decide",
        }
    }
}

/// A review DCC sent for the agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SentReview {
    pub event: ReviewEvent,
    pub comments: u32,
    /// What the forge did not take, in its words.
    pub warning: Option<String>,
}

/// Why a review that was to go by itself did not: said on its card, so
/// "reviewed" with nothing on the pull request is never left unexplained.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NotSent {
    /// The agent's answer could not be read as a review.
    Unreadable(String),
    /// No comment and no text to send.
    Nothing,
    /// The forge refused it, in its words.
    Refused(String),
    /// The person's account reviewed this pull request while the agent was
    /// at it: themselves, or the Reviewer of another computer of theirs.
    AlreadyReviewed,
}

/// What to send of a finished review, if anything: the comments alone when
/// only commenting is granted, when the review does not decide ("not
/// decided yet", or no verdict: what it asks is for the author to read) or
/// when the forge refuses the decision here (the person's own pull request,
/// a draft); and nothing the forge would not take (no comment and no text;
/// asking for changes without saying why).
pub fn plan(
    send: ReviewSend,
    verdict: Option<Verdict>,
    decision_blocked: bool,
    comments: usize,
    body: &str,
) -> Option<ReviewEvent> {
    let event = match (send, verdict) {
        (ReviewSend::Ask, _) => return None,
        (ReviewSend::Decide, Some(verdict)) if !decision_blocked => verdict.event(),
        _ => ReviewEvent::Comment,
    };
    can_submit(event, comments, body, false).then_some(event)
}

/// A review ready for the forge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prepared {
    pub event: ReviewEvent,
    pub body: Option<String>,
    pub comments: Vec<DraftComment>,
}

/// The agent's answer as what goes to the forge, without what an earlier
/// conversation of `login`'s already says; `None` when it waits for the
/// person ("ask").
pub fn prepare(
    response: &str,
    item: &Item,
    detail: &Detail,
    login: Option<&str>,
    send: ReviewSend,
) -> Option<Result<Prepared, NotSent>> {
    if send == ReviewSend::Ask {
        return None;
    }
    let mut review = match parse_review(response, detail) {
        Ok(review) => review,
        Err(error) => return Some(Err(NotSent::Unreadable(error))),
    };
    // An earlier round's answer, given again: it went then.
    if review.reused {
        return Some(Err(NotSent::Nothing));
    }
    if let Some(login) = login {
        drop_repeats(&mut review, detail, login);
    }
    let decision_blocked = review.verdict.is_some_and(|verdict| {
        event_blocked(verdict.event(), item, detail.review_capabilities.as_ref()).is_some()
    });
    let summary = review.summary.trim();
    let event = plan(
        send,
        review.verdict,
        decision_blocked,
        review.comments.len(),
        summary,
    );
    Some(event.ok_or(NotSent::Nothing).map(|event| Prepared {
        event,
        body: (!summary.is_empty()).then(|| summary.to_string()),
        comments: review.comments,
    }))
}

/// What became of a review the forge answered about.
pub fn settled(event: ReviewEvent, result: SubmitResult) -> Result<SentReview, NotSent> {
    if !result.submitted {
        return Err(NotSent::Refused(result.warning.unwrap_or_else(|| {
            "the forge did not take the review".to_string()
        })));
    }
    Ok(SentReview {
        // A decision the forge left out went as a comment.
        event: if result.decision_submitted {
            event
        } else {
            ReviewEvent::Comment
        },
        comments: result.submitted_comment_count,
        warning: result.warning,
    })
}

/// Whether `login` reviewed the pull request after `started`, when the
/// agent's review began: read again right before publishing, so a pull
/// request never gets two reviews of the same code from one account
/// ("Um PR, um Revisor").
pub fn reviewed_since(detail: &Detail, login: &str, started: DateTime<Utc>) -> bool {
    last_review(detail, login).is_some_and(|at| at > started)
}

/// What the agent that asked for a review is told once DCC published it:
/// whoever asked it through a connector can now be answered.
pub fn sent_prompt(label: &str, url: &str, sent: &SentReview) -> String {
    let decision = match sent.event {
        ReviewEvent::Approve => "approved",
        ReviewEvent::RequestChanges => "changes requested",
        ReviewEvent::Comment => "commented, with no decision",
    };
    format!(
        "[DCC] Review sent: {label} — {decision}, {} comment(s).\n\nThis is DCC, not a message from the person. The review of {url} you asked for is written and DCC published it on the pull request in the person's name: {decision}, {} comment(s). If someone asked for this review through a connector (a message the person passed you, or one you read there), propose the reply there with dcc_propose_reply: one or two sentences in their language, in the same thread, saying it was reviewed and how it stands, with the pull request's link; no more than DCC told you here. If nobody is waiting for an answer, answer exactly NOTHING_TO_REPORT and nothing else. Do not ask for the review again, do not open a task and do not pass this on.",
        sent.comments, sent.comments
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_follows_the_grant_the_verdict_and_the_forge() {
        use ReviewEvent::{Approve, Comment, RequestChanges};
        let plan =
            |send, verdict, blocked, comments, body| plan(send, verdict, blocked, comments, body);
        let approve = Some(Verdict::Approve);
        let changes = Some(Verdict::RequestChanges);
        // Asking sends nothing; no verdict and "not decided yet" go as
        // comments, for the author to read.
        assert_eq!(plan(ReviewSend::Ask, approve, false, 2, "ok"), None);
        assert_eq!(
            plan(ReviewSend::Decide, None, false, 2, "ok"),
            Some(Comment)
        );
        assert_eq!(
            plan(ReviewSend::Decide, Some(Verdict::Undecided), false, 2, "ok"),
            Some(Comment)
        );
        assert_eq!(
            plan(
                ReviewSend::Comment,
                Some(Verdict::Undecided),
                false,
                0,
                "a doubt"
            ),
            Some(Comment)
        );
        // The decision goes only when granted and the forge takes it.
        assert_eq!(
            plan(ReviewSend::Decide, approve, false, 0, ""),
            Some(Approve)
        );
        assert_eq!(
            plan(ReviewSend::Decide, changes, false, 1, "why"),
            Some(RequestChanges)
        );
        assert_eq!(
            plan(ReviewSend::Comment, approve, false, 1, ""),
            Some(Comment)
        );
        assert_eq!(
            plan(ReviewSend::Decide, approve, true, 0, "fine"),
            Some(Comment)
        );
        // Nothing to say, or changes asked without saying why: it waits.
        assert_eq!(plan(ReviewSend::Comment, approve, false, 0, " "), None);
        assert_eq!(plan(ReviewSend::Decide, changes, false, 1, ""), None);
    }

    #[test]
    fn the_agent_is_told_what_went_and_asked_to_answer_who_asked() {
        let prompt = sent_prompt(
            "app#1089",
            "https://github.com/acme/app/pull/1089",
            &SentReview {
                event: ReviewEvent::Approve,
                comments: 3,
                warning: None,
            },
        );
        assert!(prompt.starts_with("[DCC] Review sent: app#1089 — approved, 3 comment(s)."));
        assert!(prompt.contains("dcc_propose_reply"));
        assert!(prompt.contains("NOTHING_TO_REPORT"));
        assert!(prompt.contains("https://github.com/acme/app/pull/1089"));
    }

    fn detail(reviews: &[(&str, &str)]) -> Detail {
        use super::super::hub::{Actor, Review};
        Detail {
            reviews: reviews
                .iter()
                .map(|(login, at)| Review {
                    author: Some(Actor {
                        login: login.to_string(),
                        ..Actor::default()
                    }),
                    submitted_at: Some(at.to_string()),
                    ..Review::default()
                })
                .collect(),
            ..Detail::default()
        }
    }

    #[test]
    fn a_review_that_landed_meanwhile_is_not_published_twice() {
        let started = DateTime::parse_from_rfc3339("2026-12-27T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        // The review the news came after, and somebody else's.
        let before = detail(&[
            ("me", "2026-12-27T09:00:00Z"),
            ("ana", "2026-12-27T10:01:00Z"),
        ]);
        assert!(!reviewed_since(&before, "me", started));
        // The other computer's, a minute after this one began.
        let after = detail(&[("Me", "2026-12-27T10:01:00Z")]);
        assert!(reviewed_since(&after, "me", started));
    }

    #[test]
    fn asking_prepares_nothing_and_an_unreadable_answer_says_so() {
        let (item, detail) = (Item::default(), Detail::default());
        assert_eq!(prepare("{}", &item, &detail, None, ReviewSend::Ask), None);
        assert!(matches!(
            prepare("not a review", &item, &detail, None, ReviewSend::Comment),
            Some(Err(NotSent::Unreadable(_)))
        ));
        // The last answer, given again because nothing changed.
        let again = r#"{"verdict":"approve","summary":"ok","comments":[],"reused":true}"#;
        assert_eq!(
            prepare(again, &item, &detail, None, ReviewSend::Decide),
            Some(Err(NotSent::Nothing))
        );
    }
}
