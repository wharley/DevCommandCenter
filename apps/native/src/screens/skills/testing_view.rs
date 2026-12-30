//! The Testes tab: its list by group (where, account, flows, limits), what
//! is picked in it, the agent's draft to review, and the page with nothing
//! written yet.

use dcc_core::domain::project_testing::{
    ProjectTesting, TESTING_FILE, TestAddress, TestEnvironment, TestFlow,
};
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::Skills;
use super::detail::{column, hint, labelled, path, title};
use super::list::Row;
use super::testing::{DRAFT, Kind, NEVER, account_key, environment_key, flow_key};
use crate::data::project_rules::joined;
use crate::data::project_testing::address_label;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon};

/// `localhost:3000`, "Endereço fixo · teste", "Só olhar".
fn environment_line(environment: &TestEnvironment, cx: &gpui::App) -> SharedString {
    if environment.production {
        return cx.t("skills.testing.lookOnly");
    }
    let kind = match &environment.address {
        TestAddress::Local { .. } => return address_label(&environment.address).into(),
        TestAddress::Url { .. } => "skills.testing.fixedAddress",
        TestAddress::Deploy { .. } => "skills.testing.deployAddress",
        TestAddress::Command { .. } => "skills.testing.commandAddress",
    };
    format!("{} · {}", cx.t(kind), cx.t("skills.testing.testKind")).into()
}

fn environment_icon(environment: &TestEnvironment) -> &'static str {
    match &environment.address {
        _ if environment.production => "eye",
        TestAddress::Local { .. } => "monitor",
        _ => "globe",
    }
}

/// What a person does, in order.
fn steps(items: &[String], cx: &Context<Skills>) -> AnyElement {
    let theme = cx.theme();
    let muted = theme.colors.muted_foreground;
    let edge = crate::ui::surface_edge(theme);
    div()
        .debug_selector(|| "testing-steps".into())
        .rounded(px(10.0))
        .border_1()
        .border_color(edge)
        .children(items.iter().enumerate().map(|(index, step)| {
            div()
                .flex()
                .gap(px(10.0))
                .px(px(14.0))
                .py(px(9.0))
                .when(index > 0, |line| line.border_t_1().border_color(edge))
                .text_size(px(12.5))
                .line_height(px(19.0))
                .child(
                    div()
                        .flex_none()
                        .w(px(16.0))
                        .text_color(muted)
                        .font_features(crate::ui::tabular_nums())
                        .child(format!("{}", index + 1)),
                )
                .child(div().flex_1().min_w_0().child(step.clone()))
        }))
        .into_any_element()
}

/// A label over plain text, with a line of explanation.
fn told(label: SharedString, text: SharedString, cx: &Context<Skills>) -> AnyElement {
    div()
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(label),
        )
        .child(
            div()
                .mt(px(3.0))
                .text_size(px(12.0))
                .line_height(px(18.0))
                .text_color(cx.theme().colors.muted_foreground)
                .child(text),
        )
        .into_any_element()
}

fn limits(items: &[String], cx: &Context<Skills>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .children(items.iter().map(|item| {
            div()
                .flex()
                .gap(px(8.0))
                .text_size(px(12.5))
                .line_height(px(19.0))
                .child(
                    div().flex_none().mt(px(3.0)).child(
                        Icon::new("ban")
                            .size(13.0)
                            .color(cx.theme().colors.muted_foreground),
                    ),
                )
                .child(div().flex_1().min_w_0().child(item.clone()))
        }))
        .into_any_element()
}

impl Skills {
    pub(super) fn testing_rows(&self, cx: &gpui::App) -> Vec<Row> {
        let testing = &self.testing.testing;
        let mut rows = Vec::new();
        let row = |key: String, icon, title: SharedString, text: SharedString| Row {
            heading: None,
            key,
            icon,
            title,
            text,
            meta: "".into(),
        };
        if self.testing.draft.is_some() {
            rows.push(row(
                DRAFT.into(),
                "wand-sparkles",
                cx.t("skills.testing.draft"),
                cx.t("skills.testing.draftLine"),
            ));
        }
        let mut group = |key: &str, items: Vec<Row>| {
            for (index, mut item) in items.into_iter().enumerate() {
                item.heading = (index == 0).then(|| cx.t(key));
                rows.push(item);
            }
        };
        group(
            "skills.testing.where",
            testing
                .environments
                .iter()
                .map(|environment| {
                    row(
                        environment_key(&environment.name),
                        environment_icon(environment),
                        environment.name.clone().into(),
                        environment_line(environment, cx),
                    )
                })
                .collect(),
        );
        group(
            "skills.testing.account",
            testing
                .accounts
                .iter()
                .map(|account| {
                    row(
                        account_key(account),
                        "key-round",
                        account.clone().into(),
                        self.account_line(account, cx),
                    )
                })
                .collect(),
        );
        group(
            "skills.testing.what",
            testing
                .flows
                .iter()
                .map(|flow| {
                    let place = if flow.environment.is_empty() {
                        cx.t("skills.testing.anyEnvironment")
                    } else {
                        flow.environment.clone().into()
                    };
                    row(flow_key(&flow.name), "route", flow.name.clone().into(), place)
                })
                .collect(),
        );
        if !testing.is_empty() {
            group(
                "skills.testing.limits",
                vec![row(
                    NEVER.into(),
                    "ban",
                    cx.t("skills.testing.never"),
                    cx.t_with(
                        "skills.testing.neverCount",
                        &Args::count(testing.never.len() as i64),
                    ),
                )],
            );
        }
        rows
    }

    pub(super) fn testing_tools(&self, cx: &mut Context<Self>) -> AnyElement {
        let blocked = self.blocked();
        let add = |id: &'static str, key: &str, kind: Kind, variant, cx: &mut Context<Self>| {
            Button::new(id)
                .variant(variant)
                .size(ButtonSize::Sm)
                .disabled(blocked)
                .on_click(cx.listener(move |skills, _, window, cx| {
                    skills.open_new_test(kind, window, cx)
                }))
                .child(Icon::new("plus").size(14.0))
                .child(cx.t(key))
        };
        div()
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .child(add(
                "testing-new-flow",
                "skills.testing.newFlow",
                Kind::Flow,
                ButtonVariant::Default,
                cx,
            ))
            .child(add(
                "testing-new-environment",
                "skills.testing.newEnvironment",
                Kind::Environment,
                ButtonVariant::Outline,
                cx,
            ))
            .children(self.keeps_accounts().then(|| {
                add(
                    "testing-new-account",
                    "skills.testing.newAccount",
                    Kind::Account,
                    ButtonVariant::Outline,
                    cx,
                )
            }))
            .into_any_element()
    }

    pub(super) fn testing_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let blocked = self.blocked();
        div()
            .debug_selector(|| "testing-empty".into())
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .justify_center()
            .p(px(30.0))
            .text_center()
            .child(
                Icon::new("circle-check-big")
                    .size(28.0)
                    .color(colors.muted_foreground),
            )
            .child(
                div()
                    .mt(px(14.0))
                    .text_size(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(cx.t("skills.testing.emptyTitle")),
            )
            .child(
                div()
                    .mt(px(6.0))
                    .max_w(px(430.0))
                    .text_size(px(13.0))
                    .line_height(px(20.0))
                    .text_color(colors.muted_foreground)
                    .child(cx.t("skills.testing.emptyText")),
            )
            .child(
                div()
                    .mt(px(18.0))
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("testing-draft")
                            .size(ButtonSize::Sm)
                            .disabled(blocked)
                            .on_click(cx.listener(|skills, _, _, cx| skills.ask_for_draft(cx)))
                            .child(Icon::new("wand-sparkles").size(14.0))
                            .child(cx.t("skills.testing.buildWithAgent")),
                    )
                    .child(
                        Button::new("testing-write")
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .disabled(blocked)
                            .on_click(cx.listener(|skills, _, window, cx| {
                                skills.open_new_test(Kind::Flow, window, cx)
                            }))
                            .child(Icon::new("pencil").size(13.0))
                            .child(cx.t("skills.testing.write")),
                    ),
            )
            .child(
                div()
                    .mt(px(16.0))
                    .max_w(px(430.0))
                    .text_size(px(12.0))
                    .line_height(px(18.0))
                    .text_color(colors.muted_foreground)
                    .child(cx.t("skills.testing.emptyNote")),
            )
            .into_any_element()
    }

    pub(super) fn testing_detail(
        &self,
        key: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let testing = &self.testing.testing;
        if let Some(draft) = self.testing.draft.clone().filter(|_| key == Some(DRAFT)) {
            return self.draft_detail(&draft, cx);
        }
        if key == Some(NEVER) {
            return self.never_detail(testing.never.clone(), cx);
        }
        let find = |own: String| key == Some(own.as_str());
        if let Some(flow) = testing.flows.iter().find(|flow| find(flow_key(&flow.name))) {
            return self.flow_detail(flow.clone(), cx);
        }
        let environment = testing
            .environments
            .iter()
            .find(|environment| find(environment_key(&environment.name)));
        if let Some(environment) = environment {
            return self.environment_detail(environment.clone(), cx);
        }
        if let Some(account) = testing.accounts.iter().find(|name| find(account_key(name))) {
            return self.account_detail(account, cx);
        }
        self.nothing("circle-check-big", cx.t("skills.testing.emptyTitle"), cx)
            .into_any_element()
    }

    fn flow_detail(&self, flow: TestFlow, cx: &mut Context<Self>) -> AnyElement {
        let mut parts = vec![title(
            flow.name.clone().into(),
            cx.t("skills.testing.flowText"),
            cx,
        )];
        if !flow.steps.is_empty() {
            parts.push(steps(&flow.steps, cx));
        }
        let place = if flow.environment.is_empty() {
            cx.t("skills.testing.anyEnvironment")
        } else {
            flow.environment.clone().into()
        };
        parts.push(told(cx.t("skills.testing.whereOne"), place, cx));
        if flow.when_changed.is_empty() {
            parts.push(told(
                cx.t("skills.testing.when"),
                cx.t("skills.testing.whenAny"),
                cx,
            ));
        } else {
            parts.push(labelled(
                cx.t("skills.testing.when"),
                joined(&flow.when_changed),
                cx,
            ));
            parts.push(hint(cx.t("skills.testing.whenHint"), cx));
        }
        parts.push(path(TESTING_FILE.into(), cx));
        let blocked = self.blocked();
        let (now, name, gone) = (flow.clone(), flow.name.clone(), flow.name.clone());
        let actions = self.actions(
            ["testing-edit", "testing-delete"],
            move |skills, window, cx| skills.open_testing(Kind::Flow, &name, window, cx),
            move |skills, cx| skills.delete_testing(Kind::Flow, &gone, cx),
            cx,
        );
        let foot = div()
            .flex()
            .flex_1()
            .items_center()
            .gap(px(8.0))
            .child(
                Button::new("testing-now")
                    .size(ButtonSize::Sm)
                    .disabled(blocked)
                    .on_click(cx.listener(move |skills, _, _, cx| skills.ask_for_test(&now, cx)))
                    .child(Icon::new("play").size(13.0))
                    .child(cx.t("skills.testing.testNow")),
            )
            .child(actions)
            .into_any_element();
        self.side("testing-flow", column(parts), Some(foot), cx)
    }

    fn environment_detail(
        &self,
        environment: TestEnvironment,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut parts = vec![
            title(
                environment.name.clone().into(),
                cx.t(if environment.production {
                    "skills.testing.productionText"
                } else {
                    "skills.testing.environmentText"
                }),
                cx,
            ),
            labelled(
                cx.t(match &environment.address {
                    TestAddress::Deploy { .. } => "skills.testing.deployName",
                    TestAddress::Command { .. } => "skills.testing.commandName",
                    _ => "skills.testing.address",
                }),
                address_label(&environment.address),
                cx,
            ),
        ];
        if let TestAddress::Local { command, .. } = &environment.address
            && !command.trim().is_empty()
        {
            parts.push(labelled(cx.t("skills.testing.start"), command.clone(), cx));
        }
        match &environment.address {
            TestAddress::Deploy { .. } => {
                parts.push(hint(cx.t("skills.testing.deployHint"), cx))
            }
            TestAddress::Command { .. } => {
                parts.push(hint(cx.t("skills.testing.commandHint"), cx))
            }
            _ => {}
        }
        if let Some(header) = self.header_line(&environment.name) {
            parts.push(labelled(cx.t("skills.testing.headerShort"), header, cx));
        }
        if let Some(unasked) = self.unasked_line(&environment.name, cx) {
            parts.push(told(cx.t("skills.testing.unasked"), unasked, cx));
        }
        parts.push(path(TESTING_FILE.into(), cx));
        let (name, gone) = (environment.name.clone(), environment.name);
        let foot = self.actions(
            ["testing-edit", "testing-delete"],
            move |skills, window, cx| skills.open_testing(Kind::Environment, &name, window, cx),
            move |skills, cx| skills.delete_testing(Kind::Environment, &gone, cx),
            cx,
        );
        self.side("testing-environment", column(parts), Some(foot), cx)
    }

    fn never_detail(&self, never: Vec<String>, cx: &mut Context<Self>) -> AnyElement {
        let mut parts = vec![title(
            cx.t("skills.testing.never"),
            cx.t("skills.testing.neverText"),
            cx,
        )];
        if never.is_empty() {
            parts.push(hint(cx.t("skills.testing.neverEmpty"), cx));
        } else {
            parts.push(limits(&never, cx));
        }
        parts.push(path(TESTING_FILE.into(), cx));
        let foot = Button::new("testing-edit")
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .disabled(self.blocked())
            .on_click(cx.listener(|skills, _, window, cx| {
                skills.open_testing(Kind::Never, "", window, cx)
            }))
            .child(Icon::new("pencil").size(13.0))
            .child(cx.t("skills.edit"))
            .into_any_element();
        self.side("testing-never", column(parts), Some(foot), cx)
    }

    /// The whole draft, as the agent left it, to save or throw away.
    fn draft_detail(&self, draft: &ProjectTesting, cx: &mut Context<Self>) -> AnyElement {
        let mut parts = vec![title(
            cx.t("skills.testing.draft"),
            cx.t(if self.testing.testing.is_empty() {
                "skills.testing.draftText"
            } else {
                "skills.testing.draftReplaces"
            }),
            cx,
        )];
        for environment in &draft.environments {
            let mut line = address_label(&environment.address);
            if let TestAddress::Local { command, .. } = &environment.address
                && !command.trim().is_empty()
            {
                line = format!("{line} · {command}");
            }
            if environment.production {
                line = format!("{line} · {}", cx.t("skills.testing.lookOnly"));
            }
            parts.push(labelled(environment.name.clone().into(), line, cx));
        }
        if !draft.accounts.is_empty() {
            parts.push(told(
                cx.t("skills.testing.account"),
                joined(&draft.accounts).into(),
                cx,
            ));
        }
        for flow in &draft.flows {
            parts.push(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(flow.name.clone())
                    .into_any_element(),
            );
            parts.push(steps(&flow.steps, cx));
        }
        if !draft.never.is_empty() {
            parts.push(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(cx.t("skills.testing.never"))
                    .into_any_element(),
            );
            parts.push(limits(&draft.never, cx));
        }
        let blocked = self.blocked();
        let foot = div()
            .flex()
            .flex_1()
            .items_center()
            .justify_between()
            .child(
                Button::new("testing-draft-save")
                    .size(ButtonSize::Sm)
                    .disabled(blocked)
                    .on_click(cx.listener(|skills, _, _, cx| skills.answer_draft(true, cx)))
                    .child(cx.t("skills.testing.save")),
            )
            .child(
                Button::new("testing-draft-discard")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .disabled(blocked)
                    .on_click(cx.listener(|skills, _, _, cx| skills.answer_draft(false, cx)))
                    .child(cx.t("skills.testing.discard")),
            )
            .into_any_element();
        self.side("testing-draft-detail", column(parts), Some(foot), cx)
    }
}
