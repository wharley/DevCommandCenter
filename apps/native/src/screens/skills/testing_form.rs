//! What is written in Testes: a flow (steps, where, when), an environment
//! (this computer or a fixed address) or the limits.

use gpui::{AnyElement, Context, FontWeight, SharedString, Window, div, prelude::*, px};

use super::Skills;
use super::testing::{Kind, TestingForm};
use crate::i18n::Translate;
use crate::theme::ActiveTheme;

use crate::ui::{Button, ButtonVariant, Switch, ToggleGroup, spinner};

fn label(text: SharedString) -> gpui::Div {
    div()
        .mb(px(8.0))
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

impl Skills {
    pub(super) fn testing_note(&self, key: &str, cx: &Context<Self>) -> AnyElement {
        div()
            .mt(px(8.0))
            .text_size(px(11.0))
            .line_height(px(16.0))
            .text_color(cx.theme().colors.muted_foreground)
            .child(cx.t(key))
            .into_any_element()
    }

    fn testing_heading(&self, form: &TestingForm, cx: &Context<Self>) -> AnyElement {
        let new = form.is_new();
        let (title, text) = match form.kind {
            Kind::Flow if new => ("skills.testing.newFlow", "skills.testing.flowText"),
            Kind::Flow => ("skills.testing.editFlow", "skills.testing.flowText"),
            Kind::Environment if new => (
                "skills.testing.newEnvironment",
                "skills.testing.environmentText",
            ),
            Kind::Environment => (
                "skills.testing.editEnvironment",
                "skills.testing.environmentText",
            ),
            Kind::Never => ("skills.testing.never", "skills.testing.neverText"),
            Kind::Account if new => ("skills.testing.newAccount", "skills.testing.accountKeptText"),
            Kind::Account => ("skills.testing.account", "skills.testing.accountKeptText"),
        };
        div()
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(cx.t(title)),
            )
            .child(
                div()
                    .mt(px(3.0))
                    .text_size(px(12.0))
                    .line_height(px(18.0))
                    .text_color(cx.theme().colors.muted_foreground)
                    .child(cx.t(text)),
            )
            .into_any_element()
    }

    pub(super) fn testing_list_field(
        &self,
        form: &TestingForm,
        key: &str,
        note: &str,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let focused = gpui::Focusable::focus_handle(form.list.read(cx), cx).is_focused(window);
        div()
            .child(label(cx.t(key)))
            .child(
                div()
                    .debug_selector(|| "testing-list".into())
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(px(10.0))
                    .border_1()
                    .border_color(if focused {
                        theme.colors.ring
                    } else {
                        crate::ui::surface_edge(theme)
                    })
                    .bg(theme.colors.popover)
                    .text_size(px(12.0))
                    .line_height(px(20.4))
                    .child(form.list.clone()),
            )
            .child(self.testing_note(note, cx))
            .into_any_element()
    }

    /// Where a flow is tested: any environment, or one of the project's.
    fn testing_places(&self, form: &TestingForm, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let edge = crate::ui::surface_edge(cx.theme());
        let names = std::iter::once(String::new()).chain(
            self.testing
                .testing
                .environments
                .iter()
                .map(|environment| environment.name.clone()),
        );
        let chips: Vec<AnyElement> = names
            .enumerate()
            .map(|(index, name)| {
                let chosen = form.environment.to_lowercase() == name.to_lowercase();
                let text: SharedString = if name.is_empty() {
                    cx.t("skills.testing.anyEnvironment")
                } else {
                    name.clone().into()
                };
                div()
                    .id(("testing-place", index))
                    .debug_selector(move || format!("testing-place-{index}"))
                    .max_w(px(240.0))
                    .truncate()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(edge)
                    .text_size(px(12.0))
                    .cursor_pointer()
                    .when(chosen, |chip| {
                        chip.bg(colors.accent).font_weight(FontWeight::MEDIUM)
                    })
                    .when(!chosen, |chip| chip.text_color(colors.muted_foreground))
                    .on_click(cx.listener(move |skills, _, _, cx| {
                        let name = name.clone();
                        skills.change_form(|form| form.environment = name, cx)
                    }))
                    .child(text)
                    .into_any_element()
            })
            .collect();
        div()
            .child(label(cx.t("skills.testing.whereOne")))
            .child(div().flex().flex_wrap().gap(px(7.0)).children(chips))
            .into_any_element()
    }

    pub(super) fn testing_body(
        &self,
        form: &TestingForm,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut parts = vec![self.testing_heading(form, cx)];
        if form.kind != Kind::Never {
            parts.push(self.rule_field(cx.t("skills.testing.name"), &form.name, false, window, cx));
        }
        match form.kind {
            Kind::Never => {
                parts.push(self.testing_list_field(
                    form,
                    "skills.testing.never",
                    "skills.testing.onePerLine",
                    window,
                    cx,
                ))
            }
            Kind::Flow => {
                parts.push(self.testing_list_field(
                    form,
                    "skills.testing.steps",
                    "skills.testing.onePerLine",
                    window,
                    cx,
                ));
                parts.push(self.testing_places(form, cx));
                parts.push(
                    div()
                        .child(self.rule_field(
                            cx.t("skills.testing.whenOptional"),
                            &form.when_changed,
                            true,
                            window,
                            cx,
                        ))
                        .child(self.testing_note("skills.testing.whenFormHint", cx))
                        .into_any_element(),
                );
            }
            Kind::Environment => self.environment_fields(form, &mut parts, window, cx),
            Kind::Account => self.account_form(form, &mut parts, window, cx),
        }
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(18.0))
            .children(parts)
            .into_any_element()
    }

    fn environment_fields(
        &self,
        form: &TestingForm,
        parts: &mut Vec<AnyElement>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity().downgrade();
        let kinds = vec![
            cx.t("skills.testing.thisComputer"),
            cx.t("skills.testing.fixedAddress"),
        ];
        parts.push(
            div()
                .child(label(cx.t("skills.testing.addressFrom")))
                .child(
                    ToggleGroup::new("testing-kind", kinds, Some(usize::from(!form.local)))
                        .on_select(move |index, _, cx| {
                            let _ =
                                this.update(cx, |skills, cx| skills.set_local(index == 0, cx));
                        }),
                )
                .into_any_element(),
        );
        if form.local {
            parts.push(
                div()
                    .child(
                        div()
                            .flex()
                            .gap(px(14.0))
                            .child(self.rule_field(
                                cx.t("skills.testing.port"),
                                &form.address,
                                true,
                                window,
                                cx,
                            ))
                            .child(self.rule_field(
                                cx.t("skills.testing.startOptional"),
                                &form.start,
                                true,
                                window,
                                cx,
                            )),
                    )
                    .child(self.testing_note("skills.testing.localHint", cx))
                    .into_any_element(),
            );
            return;
        }
        parts.push(self.rule_field(
            cx.t("skills.testing.address"),
            &form.address,
            true,
            window,
            cx,
        ));
        let this = cx.entity().downgrade();
        let colors = cx.theme().colors.clone();
        parts.push(
            div()
                .flex()
                .items_center()
                .gap(px(14.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .child(cx.t("skills.testing.isTest")),
                        )
                        .child(
                            div()
                                .mt(px(2.0))
                                .text_size(px(11.5))
                                .line_height(px(17.0))
                                .text_color(colors.muted_foreground)
                                .child(cx.t("skills.testing.isTestHint")),
                        ),
                )
                .child(
                    Switch::new("testing-is-test", !form.production).on_toggle(move |on, _, cx| {
                        let _ = this.update(cx, |skills, cx| {
                            skills.change_form(|form| form.production = !on, cx)
                        });
                    }),
                )
                .into_any_element(),
        );
    }

    pub(super) fn testing_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(11.5))
                    .line_height(px(16.0))
                    .text_color(cx.theme().colors.muted_foreground)
                    .children(self.saves_in(cx)),
            )
            .child(
                Button::new("testing-cancel")
                    .variant(ButtonVariant::Ghost)
                    .disabled(self.busy)
                    .on_click(cx.listener(|skills, _, _, cx| skills.close_testing(cx)))
                    .child(cx.t("skills.cancel")),
            )
            .child(
                Button::new("testing-save")
                    .disabled(self.busy)
                    .on_click(cx.listener(|skills, _, _, cx| skills.save_testing(cx)))
                    .children(self.busy.then(|| spinner("testing-saving", 14.0)))
                    .child(cx.t("skills.testing.saveOne")),
            )
            .into_any_element()
    }
}
