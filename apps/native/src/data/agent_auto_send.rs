//! What an agent may send without asking the person first (Compozy's
//! `auto_accept`: an explicit grant for one kind of action, with a ceiling
//! a day): the review the Reviewer writes of a pull request, per project,
//! and the delivery of a task it opened (commit, push, pull request), per
//! project. A reply an agent proposes always waits for "Enviar". Off
//! everywhere until the person turns it on, on the agent's page; "Pausar
//! todos" holds it too. The grants and their rules live with the triggers
//! (`dcc_tauri::agent_triggers::auto_send`); here, what the screen says.
//!
//! The merge is never here: it stays the person's.

use crate::i18n::{Args, Translate};

pub use dcc_core::domain::pr_review::send::{NotSent, SentReview};
pub use dcc_tauri::agent_triggers::auto_send::{AutoSend, MAX_DELIVER_NOTE, ReviewSend};

/// How the app says it, in the person's language.
pub trait InWords {
    fn words(&self, cx: &gpui::App) -> String;
}

impl InWords for NotSent {
    fn words(&self, cx: &gpui::App) -> String {
        let key = |name: &str| format!("agents.autoSend.notSent.{name}");
        match self {
            Self::Nothing => cx.t(&key("nothing")).to_string(),
            Self::AlreadyReviewed => cx.t(&key("alreadyReviewed")).to_string(),
            Self::Unreadable(why) => cx
                .t_with(
                    &key("unreadable"),
                    &Args::default().with("error", why.clone()),
                )
                .to_string(),
            Self::Refused(why) => cx
                .t_with(&key("refused"), &Args::default().with("error", why.clone()))
                .to_string(),
        }
    }
}

impl InWords for SentReview {
    /// "aprovou · 3 comentários".
    fn words(&self, cx: &gpui::App) -> String {
        let decision = cx.t(&format!("agents.autoSend.sent.{}", self.event.key()));
        let key = match self.comments {
            0 => return decision.to_string(),
            1 => "agents.autoSend.sent.oneComment",
            _ => "agents.autoSend.sent.comments",
        };
        let comments = cx.t_with(
            key,
            &Args::default().with("count", self.comments.to_string()),
        );
        format!("{decision} · {comments}")
    }
}
