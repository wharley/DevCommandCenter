//! What the next message quotes, shown as a strip at the top of the field
//! and sent as a blockquote ahead of the person's words: an answer brought
//! from "À parte", or a passage picked in the thread with "Responder"
//! (Orca's reply strip: an icon, whom it answers, the first line, ✕). One
//! at a time — picking another replaces it.

use gpui::{AnyElement, Context, FontWeight, Window, div, prelude::*, px};

use super::Composer;
use crate::data::side_questions::blockquote;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::Icon;

/// Whose words a reply answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplyTo {
    /// The agent of the conversation, by name ("Claude").
    Agent(String),
    /// The person's own message.
    You,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Quote {
    /// An answer brought back from "À parte".
    Aside(String),
    /// A passage picked in the thread.
    Reply { text: String, to: ReplyTo },
}

impl Quote {
    pub(crate) fn text(&self) -> &str {
        match self {
            Quote::Aside(text) | Quote::Reply { text, .. } => text,
        }
    }

    /// The strip's label: "À parte", "Respondendo a Claude"…
    fn strip_label(&self, cx: &gpui::App) -> String {
        match self {
            Quote::Aside(_) => cx.t("sideQuestion.title").to_string(),
            Quote::Reply { to, .. } => to_label(to, "reply.to", "reply.toYou", cx),
        }
    }

    /// The label the agent and the thread read ahead of the passage.
    fn sent_label(&self, cx: &gpui::App) -> String {
        match self {
            Quote::Aside(_) => cx.t("sideQuestion.title").to_string(),
            Quote::Reply { to, .. } => to_label(to, "reply.to", "reply.sentYou", cx),
        }
    }

    fn icon(&self) -> &'static str {
        match self {
            Quote::Aside(_) => "message-circle",
            Quote::Reply { .. } => "reply",
        }
    }
}

fn to_label(to: &ReplyTo, agent: &str, you: &str, cx: &gpui::App) -> String {
    match to {
        ReplyTo::Agent(name) => cx
            .t_with(agent, &Args::default().with("agent", name.clone()))
            .to_string(),
        ReplyTo::You => cx.t(you).to_string(),
    }
}

/// The passage as a blockquote that opens with whose it is.
fn quoted(label: &str, text: &str) -> String {
    blockquote(&format!("**{label}:** {}", text.trim()))
}

impl Composer {
    /// "Responder" on a passage of the thread: it waits at the top of the
    /// field, which takes the keyboard.
    pub fn set_reply(
        &mut self,
        text: String,
        to: ReplyTo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.session.usable() || text.trim().is_empty() {
            return;
        }
        self.quote = Some(Quote::Reply { text, to });
        self.focus(window, cx);
        cx.notify();
    }

    /// What goes out: the quote, then the field.
    pub(crate) fn with_quote(&self, prompt: String, cx: &gpui::App) -> String {
        match &self.quote {
            Some(quote) => format!(
                "{}\n\n{prompt}",
                quoted(&quote.sent_label(cx), quote.text())
            ),
            None => prompt,
        }
    }
}

/// The strip at the top of the field: icon, whom it answers, the passage's
/// first line, ✕.
pub(super) fn quote_strip(composer: &Composer, cx: &mut Context<Composer>) -> Option<AnyElement> {
    let quote = composer.quote.as_ref()?;
    let theme = cx.theme().clone();
    let colors = &theme.colors;
    let line = quote
        .text()
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .to_string();
    let (accent, label) = match quote {
        Quote::Aside(_) => (Some(colors.accent_calm), quote.strip_label(cx)),
        Quote::Reply { .. } => (None, quote.strip_label(cx)),
    };
    let strip = div()
        .debug_selector(|| "composer-quote".into())
        .flex()
        .items_center()
        .gap(px(6.0))
        .mb(px(8.0))
        .pl(px(10.0))
        .pr(px(4.0))
        .py(px(4.0))
        .rounded(px(9.0))
        .text_size(px(12.0))
        .text_color(colors.muted_foreground);
    let strip = match accent {
        Some(accent) => strip
            .border_1()
            .border_color(accent.opacity(0.35))
            .bg(accent.opacity(0.06)),
        None => strip.bg(colors.muted.opacity(0.7)),
    };
    Some(
        strip
            .child(
                Icon::new(quote.icon())
                    .size(13.0)
                    .color(accent.unwrap_or(colors.muted_foreground)),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(accent.unwrap_or(colors.foreground))
                    .child(label),
            )
            .child(div().flex_shrink_0().child("·"))
            .child(div().flex_1().min_w_0().truncate().child(line))
            .child(
                div()
                    .id("composer-quote-clear")
                    .debug_selector(|| "composer-quote-clear".into())
                    .flex_shrink_0()
                    .size(px(20.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme.radius.sm)
                    .cursor_pointer()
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
    fn the_passage_goes_as_a_labelled_blockquote() {
        assert_eq!(
            super::quoted("À parte", "Arredonda no fim.\n\nSoma em centavos."),
            "> **À parte:** Arredonda no fim.\n>\n> Soma em centavos."
        );
        assert_eq!(
            super::quoted("Respondendo a Claude", "  O cupom vive no pedido.  "),
            "> **Respondendo a Claude:** O cupom vive no pedido."
        );
    }
}
