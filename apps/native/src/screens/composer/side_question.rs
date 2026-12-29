//! The composer's part in "À parte": `/btw …` goes to the side panel instead
//! of the conversation, and an answer brought back from there waits in the
//! field as a quote (`reply`), to go ahead of the next message.

use gpui::{Context, Window};

use super::{Composer, ComposerEvent, slash};

impl Composer {
    /// `/btw` needs a conversation to ask about.
    pub(crate) fn side_questions_offered(&self) -> bool {
        !self.quick && !self.float && self.session.session_id.is_some()
    }

    /// Sends `/btw …` to the side panel; false when the field holds no
    /// side question.
    pub(crate) fn send_side_question(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.side_questions_offered() {
            return false;
        }
        let prompt = self.prompt(cx);
        let Some(question) = slash::side_question(&prompt).map(str::to_string) else {
            return false;
        };
        if question.is_empty() {
            return true;
        }
        if self.files_going() {
            self.ask_after_files(question, cx);
            return true;
        }
        self.take_field(cx);
        cx.emit(ComposerEvent::SideQuestion(question));
        true
    }

    /// "Trazer para a conversa": the answer waits above the field.
    pub fn set_quote(
        &mut self,
        quote: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.session.usable() {
            return;
        }
        self.quote = quote
            .filter(|quote| !quote.trim().is_empty())
            .map(super::reply::Quote::Aside);
        self.focus(window, cx);
        cx.notify();
    }
}
