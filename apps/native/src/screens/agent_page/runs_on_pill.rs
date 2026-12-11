//! "Roda em" as Synara's capsule at the right of a mate's thread strip,
//! for the Coordinator in the head of the team's conversation: a small
//! pill on a faint fill with the provider's mark, the model and the effort
//! in a muted word. A click opens the composer's own picker
//! (`composer::picker`); closing it saves what changed, as "Salvar" would.

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};

use super::editor::AgentEditor;
use crate::project::ProviderIcon;
use crate::screens::composer::picker::model_menu;
use crate::theme::ActiveTheme;
use crate::ui::popover::PopoverSide;

impl AgentEditor {
    /// The editor drawn as the capsule alone.
    pub(crate) fn pill_only(mut self) -> Self {
        self.pill = true;
        self
    }

    /// Whether what it runs on moved from what is stored.
    pub(crate) fn runs_on_changed(&self) -> bool {
        self.provider_id != self.agent.provider_id
            || self.model != self.agent.model
            || self.effort != self.agent.effort
            || self.account_id != self.agent.account_id
    }

    pub(super) fn runs_on_pill(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let open = self.picker.open;
        let model = self
            .model_label()
            .unwrap_or_else(|| self.summary(cx).to_string());
        let effort = self.effort_label(cx);
        let fill = colors.foreground.opacity(0.05);
        let hover = colors.foreground.opacity(0.08);
        let trigger = div()
            .id("room-runs-on")
            .debug_selector(|| "room-runs-on".into())
            .flex()
            .h(px(24.0))
            .max_w(px(260.0))
            .items_center()
            .gap(px(5.0))
            .rounded_full()
            .px(px(9.0))
            .bg(if open { hover } else { fill })
            .hover(move |pill| pill.bg(hover))
            .text_size(px(11.5))
            .cursor_pointer()
            .children(
                self.provider_id
                    .as_deref()
                    .map(|provider| ProviderIcon::new(provider).size(12.0)),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.foreground)
                    .child(model),
            )
            .children(effort.map(|effort| {
                div()
                    .flex_none()
                    .text_color(colors.muted_foreground)
                    .child(effort)
            }))
            .into_any_element();
        model_menu(self, "room-runs-popover", trigger, PopoverSide::Bottom, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn only_a_new_model_or_effort_or_account_counts_as_a_change(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_global(crate::theme::Theme::new(
                crate::theme::ThemePreference::Light,
                gpui::WindowAppearance::Light,
            ));
            crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
            crate::ui::text_input::bind_keys(cx);
        });
        let mut agent = super::super::editor_role::blank_agent();
        agent.id = "dcc-guide".into();
        agent.provider_id = Some("codex".into());
        agent.model = Some("gpt-6.1-terra".into());
        let window =
            cx.add_window(|window, cx| AgentEditor::new(agent, Vec::new(), window, cx).pill_only());
        window
            .update(cx, |editor, _, cx| {
                assert!(!editor.runs_on_changed());
                editor.set_execution(Some("codex".into()), Some("gpt-6.2-sol".into()), None, cx);
                assert!(editor.runs_on_changed());
            })
            .unwrap();
    }
}
