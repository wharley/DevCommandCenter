//! A rule's form: title and text, where it applies, then the optional check
//! ("when this changes, this must change too"); the footer says where the
//! rule goes and saves it.

use gpui::{AnyElement, Context, Entity, FontWeight, SharedString, Window, div, prelude::*, px};

use super::Skills;
use super::rules::RuleForm;
use crate::i18n::Translate;
use crate::theme::color::mix_srgb;
use crate::theme::{ActiveTheme, fonts};
use crate::ui::text_input::TextInput;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, spinner};

impl Skills {
    pub(super) fn rule_heading(&self, form: &RuleForm, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let title = if form.name.is_empty() {
            "skills.rules.new"
        } else {
            "skills.rules.editTitle"
        };
        div()
            .flex()
            .items_center()
            .gap(px(9.0))
            .px(px(24.0))
            .py(px(12.0))
            .border_t_1()
            .border_color(crate::ui::surface_edge(cx.theme()))
            .child(
                Button::new("rules-back")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconSm)
                    .disabled(self.busy)
                    .on_click(cx.listener(|skills, _, _, cx| skills.close_rule(cx)))
                    .child(Icon::new("arrow-left").size(15.0)),
            )
            .child(
                div()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(cx.t(title)),
                    )
                    .child(
                        div()
                            .mt(px(3.0))
                            .text_size(px(11.0))
                            .line_height(px(16.5))
                            .text_color(colors.muted_foreground)
                            .child(cx.t("skills.rules.formHint")),
                    ),
            )
            .into_any_element()
    }

    fn rule_field(
        &self,
        label: SharedString,
        input: &Entity<TextInput>,
        mono: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let colors = &cx.theme().colors;
        let focused = gpui::Focusable::focus_handle(input.read(cx), cx).is_focused(window);
        div()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .mb(px(8.0))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label),
            )
            .child(
                div()
                    .h(px(32.0))
                    .flex()
                    .items_center()
                    .px(px(10.0))
                    .rounded(px(10.0))
                    .border_1()
                    .border_color(if focused {
                        colors.ring
                    } else {
                        crate::ui::surface_edge(cx.theme())
                    })
                    .bg(colors.popover)
                    .text_size(px(12.0))
                    .when(mono, |field| field.font_family(fonts::MONO))
                    .child(input.clone()),
            )
            .into_any_element()
    }

    pub(super) fn rule_body(
        &self,
        form: &RuleForm,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let colors = theme.colors.clone();
        let edge = crate::ui::surface_edge(theme);
        let section = || {
            div()
                .p(px(18.0))
                .rounded(theme.radius.surface)
                .border_1()
                .border_color(edge)
                .bg(colors.background)
        };
        let note = |key: &str, cx: &Context<Self>| {
            div()
                .mt(px(8.0))
                .text_size(px(10.0))
                .line_height(px(15.0))
                .text_color(colors.muted_foreground)
                .child(cx.t(key))
        };
        let body_focus = gpui::Focusable::focus_handle(form.body.read(cx), cx).is_focused(window);
        let text = section()
            .child(self.rule_field(cx.t("skills.rules.title"), &form.title, false, window, cx))
            .child(
                div()
                    .mt(px(18.0))
                    .child(
                        div()
                            .mb(px(8.0))
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(cx.t("skills.rules.body")),
                    )
                    .child(
                        div()
                            .min_h(px(160.0))
                            .px(px(12.0))
                            .py(px(8.0))
                            .rounded(px(10.0))
                            .border_1()
                            .border_color(if body_focus { colors.ring } else { edge })
                            .bg(colors.popover)
                            .text_size(px(12.0))
                            .line_height(px(20.4))
                            .child(form.body.clone()),
                    ),
            )
            .child(
                div()
                    .mt(px(18.0))
                    .child(self.rule_field(
                        cx.t("skills.rules.paths"),
                        &form.paths,
                        true,
                        window,
                        cx,
                    ))
                    .child(note("skills.rules.pathsHint", cx)),
            );
        let check = section()
            .bg(mix_srgb(colors.accent_calm, 0.03, colors.background))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(
                        Icon::new("list-checks")
                            .size(15.0)
                            .color(colors.accent_calm),
                    )
                    .child(cx.t("skills.rules.checkTitle")),
            )
            .child(note("skills.rules.checkHint", cx))
            .child(
                div()
                    .mt(px(14.0))
                    .flex()
                    .gap(px(14.0))
                    .child(self.rule_field(
                        cx.t("skills.rules.when"),
                        &form.when_changed,
                        true,
                        window,
                        cx,
                    ))
                    .child(self.rule_field(
                        cx.t("skills.rules.requires"),
                        &form.requires_changed,
                        true,
                        window,
                        cx,
                    )),
            );
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(18.0))
            .child(text)
            .child(check)
            .into_any_element()
    }

    pub(super) fn rule_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        div()
            .flex()
            .flex_wrap()
            .flex_none()
            .items_center()
            .gap(px(8.0))
            .px(px(28.0))
            .py(px(14.0))
            .border_t_1()
            .border_color(crate::ui::surface_edge(cx.theme()))
            .bg(mix_srgb(colors.muted, 0.25, colors.popover))
            .child(
                div()
                    .flex_1()
                    .min_w(px(120.0))
                    .text_size(px(10.0))
                    .line_height(px(15.0))
                    .text_color(colors.muted_foreground)
                    .child(cx.t("skills.rules.compileNote")),
            )
            .child(
                Button::new("rules-cancel")
                    .variant(ButtonVariant::Ghost)
                    .disabled(self.busy)
                    .on_click(cx.listener(|skills, _, _, cx| skills.close_rule(cx)))
                    .child(cx.t("skills.cancel")),
            )
            .child(
                Button::new("rules-save")
                    .disabled(self.busy)
                    .on_click(cx.listener(|skills, _, _, cx| skills.save_rule(cx)))
                    .children(self.busy.then(|| spinner("rules-saving", 14.0)))
                    .child(cx.t("skills.rules.save")),
            )
            .into_any_element()
    }
}
