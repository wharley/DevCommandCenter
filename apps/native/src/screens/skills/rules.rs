//! "Regras": what always holds in the project (`ProjectRule`), next to the
//! skills. The list with each rule's card, the examples, and the writes —
//! saved or deleted on the desktop, which rewrites the agents' instruction
//! files in the same step.

use dcc_core::domain::project_rules::ProjectRule;
use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, Subscription, Window, div, prelude::*, px,
};

use super::Skills;
use crate::data::desktop_api::{ApiError, DesktopApi};
use crate::data::project_rules::{critical_flow_example, joined, tests_example};
use crate::i18n::{Args, Translate};
use crate::theme::color::mix_srgb;
use crate::theme::{ActiveTheme, fonts};
use crate::ui::text_area::{TextArea, TextAreaEvent};
use crate::ui::text_input::{TextInput, TextInputEvent};
use crate::ui::{Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Icon, Toaster};

/// One rule being written; `name` empty for a new one.
pub(super) struct RuleForm {
    pub name: String,
    pub title: Entity<TextInput>,
    pub body: Entity<TextArea>,
    pub paths: Entity<TextInput>,
    pub when_changed: Entity<TextInput>,
    pub requires_changed: Entity<TextInput>,
    _events: Vec<Subscription>,
}

impl Skills {
    pub(super) fn open_rule(
        &mut self,
        rule: ProjectRule,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = |key: &str, cx: &Context<Self>| Translate::t(&**cx, key);
        let input = |text: String,
                     hint: gpui::SharedString,
                     window: &mut Window,
                     cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut input = TextInput::new(window, cx).with_placeholder(hint);
                input.set_text(text, cx);
                input
            })
        };
        let title = input(
            rule.title.clone(),
            t("skills.rules.titlePlaceholder", cx),
            window,
            cx,
        );
        let paths = input(
            joined(&rule.paths),
            t("skills.rules.pathsPlaceholder", cx),
            window,
            cx,
        );
        let when_changed = input(
            joined(&rule.when_changed),
            t("skills.rules.whenPlaceholder", cx),
            window,
            cx,
        );
        let requires_changed = input(
            joined(&rule.requires_changed),
            t("skills.rules.requiresPlaceholder", cx),
            window,
            cx,
        );
        let body_hint = t("skills.rules.bodyPlaceholder", cx);
        let body = cx.new(|cx| {
            let mut area = TextArea::new(window, cx).with_placeholder(body_hint);
            area.set_text(&rule.body, cx);
            area
        });
        let mut events: Vec<Subscription> = [&title, &paths, &when_changed, &requires_changed]
            .into_iter()
            .map(|field| {
                cx.subscribe(field, |skills, _, event: &TextInputEvent, cx| match event {
                    TextInputEvent::Submitted => skills.save_rule(cx),
                    TextInputEvent::Cancelled => skills.close_rule(cx),
                    _ => cx.notify(),
                })
            })
            .collect();
        events.push(cx.subscribe(
            &body,
            |skills, area, event: &TextAreaEvent, cx| match event {
                TextAreaEvent::Submitted => area.update(cx, |area, cx| area.insert("\n", cx)),
                TextAreaEvent::Cancelled => skills.close_rule(cx),
                _ => {}
            },
        ));
        window.focus(&gpui::Focusable::focus_handle(title.read(cx), cx), cx);
        self.rule_form = Some(RuleForm {
            name: rule.name,
            title,
            body,
            paths,
            when_changed,
            requires_changed,
            _events: events,
        });
        cx.notify();
    }

    pub(super) fn close_rule(&mut self, cx: &mut Context<Self>) {
        if !self.busy {
            self.rule_form = None;
            cx.notify();
        }
    }

    fn rule_write(
        &mut self,
        write: impl FnOnce(&DesktopApi, &str, &str) -> Result<String, ApiError> + Send + 'static,
        fallback: &'static str,
        done: &'static str,
        cx: &mut Context<Self>,
    ) {
        let (Some(root), Some(task)) = (self.root.clone(), self.task.clone()) else {
            return;
        };
        let api = self.api.clone();
        self.busy = true;
        cx.notify();
        self._work = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { write(&api.ok_or(ApiError::DesktopClosed)?, &root, &task) })
                .await;
            let _ = this.update(cx, |skills, cx| {
                skills.busy = false;
                match result {
                    Ok(name) => {
                        let text =
                            Translate::t_with(&**cx, done, &Args::default().with("name", name));
                        Toaster::success(text, cx);
                        skills.rule_form = None;
                        skills.refresh(cx);
                    }
                    Err(error) => {
                        let fallback = Translate::t(&**cx, fallback);
                        Toaster::error(super::message(&error, fallback), cx);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn save_rule(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.rule_form else {
            return;
        };
        let text = |input: &Entity<TextInput>| input.read(cx).text().to_string();
        let rule = crate::data::project_rules::from_fields(
            &form.name,
            &text(&form.title),
            &form.body.read(cx).text(),
            &text(&form.paths),
            &text(&form.when_changed),
            &text(&form.requires_changed),
        );
        if rule.title.is_empty() {
            Toaster::error(Translate::t(&**cx, "skills.rules.titleRequired"), cx);
            return;
        }
        let title = rule.title.clone();
        self.rule_write(
            move |api, root, task| api.rules_save(root, task, &rule).map(|_| title),
            "skills.rules.saveError",
            "skills.rules.saved",
            cx,
        );
    }

    fn delete_rule(&mut self, rule: &ProjectRule, cx: &mut Context<Self>) {
        let (name, title) = (rule.name.clone(), rule.title.clone());
        self.rule_write(
            move |api, root, task| api.rules_delete(root, task, &name).map(|()| title),
            "skills.rules.deleteError",
            "skills.rules.deleted",
            cx,
        );
    }

    /// The intro, "Nova regra" and the two examples.
    pub(super) fn rules_tools(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let blocked = self.busy || self.loading || !self.can_write();
        let example = |id: &'static str, key: &'static str, tests: bool, cx: &mut Context<Self>| {
            Button::new(id)
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .disabled(blocked)
                .on_click(cx.listener(move |skills, _, window, cx| {
                    let title = Translate::t(&**cx, key).to_string();
                    let body = Translate::t(&**cx, &format!("{key}Body")).to_string();
                    let rule = if tests {
                        tests_example(&title, &body)
                    } else {
                        critical_flow_example(&title, &body)
                    };
                    skills.open_rule(rule, window, cx);
                }))
                .child(cx.t(key))
        };
        div()
            .px(px(28.0))
            .pt(px(18.0))
            .pb(px(12.0))
            .child(
                div()
                    .text_size(px(11.0))
                    .line_height(px(17.6))
                    .text_color(colors.muted_foreground)
                    .child(cx.t("skills.rules.intro")),
            )
            .child(
                div()
                    .mt(px(12.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("rules-new")
                            .size(ButtonSize::Sm)
                            .disabled(blocked)
                            .on_click(cx.listener(|skills, _, window, cx| {
                                skills.open_rule(ProjectRule::default(), window, cx)
                            }))
                            .child(Icon::new("plus").size(15.0))
                            .child(cx.t("skills.rules.new")),
                    )
                    .child(
                        div()
                            .ml(px(6.0))
                            .text_size(px(10.0))
                            .text_color(colors.muted_foreground)
                            .child(cx.t("skills.rules.examples")),
                    )
                    .child(example(
                        "rules-example-tests",
                        "skills.rules.exampleTests",
                        true,
                        cx,
                    ))
                    .child(example(
                        "rules-example-critical",
                        "skills.rules.exampleCritical",
                        false,
                        cx,
                    )),
            )
            .into_any_element()
    }

    pub(super) fn rules_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let edge = crate::ui::surface_edge(cx.theme());
        let surface = cx.theme().radius.surface;
        if self.rules.is_empty() {
            return div()
                .py(px(40.0))
                .px(px(30.0))
                .text_center()
                .text_size(px(12.0))
                .line_height(px(20.4))
                .text_color(colors.muted_foreground)
                .child(cx.t("skills.rules.empty"))
                .into_any_element();
        }
        let blocked = self.busy || !self.can_write();
        let cards = self.rules.iter().enumerate().map(|(index, rule)| {
            let (edit, gone) = (rule.clone(), rule.clone());
            let scope = if rule.paths.is_empty() {
                cx.t("skills.rules.wholeProject").to_string()
            } else {
                joined(&rule.paths)
            };
            let first_line = rule
                .body
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or_default();
            div()
                .id(("rules-card", index))
                .debug_selector(move || format!("rules-card-{index}"))
                .flex()
                .gap(px(12.0))
                .min_w_0()
                .p(px(17.0))
                .rounded(surface)
                .border_1()
                .border_color(edge)
                .bg(colors.background)
                .shadow(crate::ui::card_shadow())
                .hover(|card| card.border_color(mix_srgb(colors.accent_calm, 0.3, colors.border)))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .size(px(34.0))
                        .items_center()
                        .justify_center()
                        .rounded(px(11.0))
                        .text_color(colors.accent_calm)
                        .bg(colors.accent_calm.opacity(0.1))
                        .child(Icon::new("shield-check").size(17.0)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(7.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(rule.title.clone()),
                                )
                                .when(rule.has_check(), |heading| {
                                    heading.child(
                                        Badge::new(
                                            cx.t("skills.rules.checked"),
                                            BadgeVariant::Outline,
                                        )
                                        .text_size(9.0),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .mt(px(5.0))
                                .text_size(px(12.0))
                                .line_height(px(19.8))
                                .text_color(colors.muted_foreground)
                                .child(first_line.to_string()),
                        )
                        .child(
                            div()
                                .mt(px(8.0))
                                .font_family(fonts::MONO)
                                .text_size(px(10.0))
                                .text_color(colors.muted_foreground)
                                .child(scope),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .gap(px(2.0))
                        .child(
                            Button::new(("rules-edit", index))
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::IconSm)
                                .disabled(blocked)
                                .on_click(cx.listener(move |skills, _, window, cx| {
                                    skills.open_rule(edit.clone(), window, cx)
                                }))
                                .child(Icon::new("pencil").size(14.0)),
                        )
                        .child(
                            Button::new(("rules-delete", index))
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::IconSm)
                                .muted()
                                .hover_text_color(colors.destructive)
                                .disabled(blocked)
                                .on_click(cx.listener(move |skills, _, _, cx| {
                                    skills.delete_rule(&gone, cx)
                                }))
                                .child(Icon::new("trash-2").size(14.0)),
                        ),
                )
                .into_any_element()
        });
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .children(cards)
            .into_any_element()
    }
}
