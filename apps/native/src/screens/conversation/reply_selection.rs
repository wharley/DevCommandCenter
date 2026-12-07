//! "Responder" on selected text: the passage goes to the top of the field
//! as a reply to whoever wrote it — the agent, by name, or the person's own
//! message — and out with the next message as a quote. Offered in the
//! right-click menu and in a small bar that shows where a drag (or a double
//! or triple click) ended, as T3's selection toolbar does; a press, a
//! scroll or Esc puts the bar away.

use dcc_core::domain::timeline::Role;
use gpui::{AnyElement, App, Context, KeyDownEvent, Pixels, Point, Window, point, px};

use super::ConversationView;
use crate::i18n::Translate;
use crate::screens::composer::reply::ReplyTo;

/// The bar sits just under the selection's last line.
const BAR_GAP: f32 = 6.0;

/// The agent's name for "Respondendo a …": the model the answer shows over
/// it ("GPT-6 Astra", "Opus 5.5"), else its brand ("Claude"), else "o agente".
fn agent_name(model: Option<&str>, provider: Option<&str>, cx: &App) -> String {
    if let Some(model) = model.filter(|model| !model.trim().is_empty()) {
        return crate::project::model_label(model);
    }
    let brand = provider.and_then(crate::project::brand_key);
    match brand {
        Some(brand) => {
            let mut chars = brand.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        }
        None => cx.t("reply.theAgent").to_string(),
    }
}

impl ConversationView {
    /// Whether the selection can be replied to: the field takes messages.
    pub(super) fn reply_offered(&self, cx: &App) -> bool {
        self.task_id.is_some() && self.composer.read(cx).session.usable()
    }

    /// Whom the passage in message `scope` answers.
    fn reply_to(&self, scope: Option<&str>, cx: &App) -> ReplyTo {
        let data = self.data.as_deref();
        let row = data
            .zip(scope)
            .and_then(|(data, scope)| data.rows.iter().find(|row| row.id == scope));
        if row.is_some_and(|row| row.role == Role::User) {
            return ReplyTo::You;
        }
        let model = row
            .and_then(|row| row.model.as_deref())
            .or(data.and_then(|data| data.model.as_deref()));
        ReplyTo::Agent(agent_name(
            model,
            data.and_then(|data| data.provider_id.as_deref()),
            cx,
        ))
    }

    /// "Responder": the selected passage waits at the top of the field.
    pub(super) fn reply_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (text, scope) = (self.selection.text(), self.selection.scope());
        self.copy_menu = None;
        self.selection_bar = None;
        let Some(text) = text.filter(|text| !text.trim().is_empty()) else {
            cx.notify();
            return;
        };
        let to = self.reply_to(scope.as_deref(), cx);
        self.selection.clear();
        self.composer
            .update(cx, |composer, cx| composer.set_reply(text, to, window, cx));
        cx.notify();
    }

    /// After a selection is made: the bar where the mouse came up.
    pub(super) fn offer_selection_bar(&mut self, at: Point<Pixels>) {
        self.selection_bar = (!self.selection.is_empty()).then(|| point(at.x, at.y + px(BAR_GAP)));
    }

    pub(super) fn hide_selection_bar(&mut self, cx: &mut Context<Self>) {
        if self.selection_bar.take().is_some() {
            cx.notify();
        }
    }

    /// Esc puts the bar away (and lets the key go on).
    pub(super) fn selection_bar_key(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" && self.selection_bar.is_some() {
            cx.stop_propagation();
            self.hide_selection_bar(cx);
        }
    }

    /// The selection's actions: "Responder" and "Perguntar à parte",
    /// whichever the conversation offers now.
    pub(super) fn selection_actions(
        &self,
        cx: &mut Context<Self>,
    ) -> Vec<crate::ui::SelectionItem> {
        let mut items: Vec<crate::ui::SelectionItem> = Vec::new();
        if self.reply_offered(cx) {
            items.push((
                "conversation-reply-selection",
                "reply",
                cx.t("reply.action"),
                Box::new(cx.listener(|view, _, window, cx| view.reply_selection(window, cx))),
            ));
        }
        if self.side.read(cx).available() {
            items.push((
                "conversation-ask-aside",
                "message-circle",
                cx.t("sideQuestion.toggle"),
                Box::new(cx.listener(|view, _, window, cx| view.ask_aside_selection(window, cx))),
            ));
        }
        items
    }

    pub(super) fn selection_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let at = self.selection_bar?;
        if self.selection.is_empty() {
            return None;
        }
        let items = self.selection_actions(cx);
        (!items.is_empty())
            .then(|| crate::ui::selection_bar("conversation-selection-bar", at, items, cx))
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::agent_name;

    #[gpui::test]
    fn the_agent_goes_by_the_model_it_shows(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
            assert_eq!(
                agent_name(Some("unknown-model-x"), Some("codex"), cx),
                "unknown-model-x"
            );
            assert_eq!(agent_name(Some(" "), Some("claude_code"), cx), "Claude");
            assert_eq!(agent_name(None, Some("codex"), cx), "Codex");
            assert_eq!(agent_name(None, Some("amp"), cx), "o agente");
            assert_eq!(agent_name(None, None, cx), "o agente");
        });
    }
}
