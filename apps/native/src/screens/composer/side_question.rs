//! The composer's part in "À parte": `/btw …` goes to the side panel instead
//! of the conversation, and an answer brought back from there waits above
//! the field as a strip, to go quoted ahead of the next message.

use gpui::{AnyElement, Context, FontWeight, Window, div, prelude::*, px};

use super::{Composer, ComposerEvent, slash};
use crate::data::side_questions::blockquote;
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::Icon;

impl Composer {
    /// `/btw` needs a conversation to ask about.
    pub(crate) fn side_questions_offered(&self) -> bool {
        !self.quick && self.session.session_id.is_some()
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
        self.quote = quote.filter(|quote| !quote.trim().is_empty());
        self.focus(window, cx);
        cx.notify();
    }

    /// What goes out: the brought answer quoted, then the field.
    pub(crate) fn with_quote(&self, prompt: String, cx: &gpui::App) -> String {
        match &self.quote {
            Some(quote) => format!("{}\n\n{prompt}", quoted(&cx.t("sideQuestion.title"), quote)),
            None => prompt,
        }
    }
}

/// The answer as a blockquote the conversation and the agent both read as
/// coming from the side question.
fn quoted(label: &str, answer: &str) -> String {
    blockquote(&format!("**{label}:** {}", answer.trim()))
}

/// The strip above the field: "À parte", the answer's first line, ✕.
pub(super) fn quote_strip(composer: &Composer, cx: &mut Context<Composer>) -> Option<AnyElement> {
    let quote = composer.quote.as_ref()?;
    let colors = cx.theme().colors.clone();
    let line = quote
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .to_string();
    Some(
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .mb(px(8.0))
            .px(px(10.0))
            .py(px(6.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(colors.accent_calm.opacity(0.35))
            .bg(colors.accent_calm.opacity(0.06))
            .text_size(px(12.0))
            .child(
                Icon::new("message-circle")
                    .size(13.0)
                    .color(colors.accent_calm),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.accent_calm)
                    .child(cx.t("sideQuestion.title")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(colors.muted_foreground)
                    .child(line),
            )
            .child(
                div()
                    .id("composer-quote-clear")
                    .flex_shrink_0()
                    .cursor_pointer()
                    .text_color(colors.muted_foreground)
                    .hover(|style| style.text_color(colors.foreground))
                    .on_click(cx.listener(|composer, _, _, cx| {
                        composer.quote = None;
                        cx.notify();
                    }))
                    .child(Icon::new("x").size(12.0)),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_answer_goes_as_a_labelled_blockquote() {
        assert_eq!(
            super::quoted("À parte", "Arredonda no fim.\n\nSoma em centavos."),
            "> **À parte:** Arredonda no fim.\n>\n> Soma em centavos."
        );
    }
}
