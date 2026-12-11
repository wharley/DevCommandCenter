//! "Roda em" as a pill, for the Coordinator in the head of the team's
//! conversation (Synara keeps the chat's model at the right of a mate's
//! thread strip): its provider's mark and its model, and on a click the
//! editor's own panel (`runs_on`). Closing the panel saves what changed,
//! as "Salvar" would; nothing else of the agent is touched.

use gpui::{AnyElement, Context, div, prelude::*, px};

use super::editor::AgentEditor;
use crate::project::ProviderIcon;
use crate::theme::ActiveTheme;
use crate::ui::Icon;
use crate::ui::popover::{Popover, PopoverAlign, PopoverSide};

impl AgentEditor {
    /// The editor drawn as the pill alone.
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
        let open = self.runs_on.open;
        let trigger = div()
            .id("room-runs-on")
            .debug_selector(|| "room-runs-on".into())
            .flex()
            .h(px(26.0))
            .max_w(px(240.0))
            .items_center()
            .gap(px(6.0))
            .rounded(px(7.0))
            .px(px(8.0))
            .text_size(px(12.0))
            .text_color(colors.muted_foreground)
            .cursor_pointer()
            .when(open, |pill| pill.bg(colors.accent))
            .hover(|pill| pill.bg(colors.accent).text_color(colors.foreground))
            .children(
                self.provider_id
                    .as_deref()
                    .map(|provider| ProviderIcon::new(provider).size(13.0)),
            )
            .child(div().min_w_0().truncate().child(self.summary(cx)))
            .child(Icon::new("chevron-down").size(12.0));
        let content = open.then(|| self.runs_on_panel(cx));
        let editor = cx.entity().downgrade();
        Popover::new(
            "room-runs-popover",
            open,
            trigger,
            move |_, _| content.unwrap_or_else(|| div().into_any_element()),
            move |open, window, cx| {
                let _ = editor.update(cx, |editor, cx| {
                    editor.open_runs_on(open, window, cx);
                    if !open && editor.runs_on_changed() {
                        editor.save(cx);
                    }
                });
            },
        )
        .side(PopoverSide::Bottom)
        .align(PopoverAlign::End)
        .side_offset(6.0)
        .width(360.0)
        .padding(0.0)
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext, TestAppContext};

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
