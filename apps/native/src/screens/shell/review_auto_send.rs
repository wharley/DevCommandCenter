//! Sending the Reviewer's review of a pull request without asking, where
//! the person granted it for that project (`data::agent_auto_send`): right
//! after the review is written, in the same background run, DCC reads the
//! answer as the hub does, drops what an earlier thread already says and
//! submits it through the hub's own route — the one "Enviar revisão"
//! calls. A review that does not decide goes as comments. What cannot go
//! (nothing to say) waits in Pull Requests as before, and so does a review
//! the forge refused.
//!
//! A review an agent asked for from its conversation (a link a source
//! brought it) is then told to that agent there, so it answers whoever
//! asked; one the Reviewer's trigger started has nobody waiting.

use chrono::{DateTime, Utc};
use dcc_core::domain::pr_review::send::{prepare, reviewed_since, settled};
use gpui::{App, Context};

use super::Shell;
use crate::data::agent_auto_send::{InWords, NotSent, ReviewSend, SentReview};
use crate::data::agent_triggers::AgentTriggers;
use crate::data::agents::AgentRecord;
use crate::data::desktop_api::DesktopApi;
use crate::data::pr_hub::{Detail, Item};
use crate::data::pr_review_jobs::PrReviewJobs;
use crate::i18n::{Args, Translate};
use crate::ui::Toaster;

/// A review that ran, and what became of sending it: `None` when sending
/// was not granted.
pub(super) struct ReviewOutcome {
    /// The pull request's, as read; empty when it was not.
    pub title: String,
    pub answer: Result<String, String>,
    pub sent: Option<Result<SentReview, NotSent>>,
}

/// Submits the review in `response`, when `send` grants it, there is
/// something the forge takes and nobody of the person's account reviewed it
/// since `started`. `reader`: the item with whose reviews are the person's.
/// Off the UI thread.
pub(super) fn send_review(
    api: &DesktopApi,
    item: &Item,
    reader: &Item,
    detail: &Detail,
    response: &str,
    send: ReviewSend,
    started: DateTime<Utc>,
) -> Option<Result<SentReview, NotSent>> {
    let login = reader.forge_login.as_deref();
    let review = match prepare(response, reader, detail, login, send)? {
        Ok(review) => review,
        Err(why) => return Some(Err(why)),
    };
    if let Some(login) = login {
        // Read again: it may have been reviewed while the agent was at it.
        // Unread, it waits for the person.
        match api.pr_hub_detail(item, false) {
            Ok(now) if !reviewed_since(&now, login, started) => {}
            Ok(_) => return Some(Err(NotSent::AlreadyReviewed)),
            Err(error) => return Some(Err(NotSent::Refused(error.to_string()))),
        }
    }
    let sent = api
        .pr_hub_submit_review(item, review.body.as_deref(), review.event, &review.comments)
        .map_err(|error| NotSent::Refused(error.to_string()))
        .and_then(|result| settled(review.event, result));
    Some(sent)
}

/// The review of `pr_id` finished: its job says it was sent, or the person
/// hears why it was not and finds the drafts in Pull Requests. True when it
/// was sent.
pub(super) fn landed(
    cx: &mut App,
    pr_id: &str,
    agent: &str,
    label: &str,
    sent: Option<Result<SentReview, NotSent>>,
) -> bool {
    let args = Args::default()
        .with("agent", agent.to_string())
        .with("task", label.to_string());
    match sent {
        Some(Ok(sent)) => {
            let title = cx.t_with("agents.room.card.reviewSent", &args);
            crate::ui::attention::notify_away(&title, &sent.words(cx));
            PrReviewJobs::sent(cx, pr_id, sent);
            true
        }
        // Said on the card, where it stays, and once on screen.
        Some(Err(why)) => {
            let text = cx.t_with("agents.autoSend.failed", &args.with("error", why.words(cx)));
            PrReviewJobs::not_sent(cx, pr_id, why);
            Toaster::error(text, cx);
            false
        }
        None => false,
    }
}

impl Shell {
    /// Tells `agent` something DCC did for it, in its own conversation
    /// (its review went, its pull request opened), unless
    /// something holds it (the quiet hours, its brake).
    pub(super) fn tell_agent(
        &mut self,
        agent: &AgentRecord,
        prompt: String,
        cx: &mut Context<Self>,
    ) {
        let Some(triggers) = cx.try_global::<AgentTriggers>() else {
            return;
        };
        if triggers
            .quiet_check(Utc::now())
            .and_then(|()| triggers.brake_check(&agent.id))
            .is_err()
        {
            return;
        }
        let Some(send) = self.home_send(agent, prompt, cx) else {
            return;
        };
        let name = agent.name.clone();
        cx.background_executor()
            .spawn(async move {
                let sent = DesktopApi::load()
                    .ok_or_else(|| "DCC is not running".to_string())
                    .and_then(|api| super::agent_wake::send_home(&api, send));
                if let Err(error) = sent {
                    eprintln!("[dcc-native] review sent, {name} not told: {error}");
                }
            })
            .detach();
    }
}
