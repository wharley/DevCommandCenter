//! The section's list: the skills (searched, with "Nova skill" and the
//! GitHub import), the rules with their examples, the files the agents
//! already read, or the catalog. Each row has a key, which is the pick.

use dcc_core::domain::project_rules::ProjectRule;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::{Section, Skills, testing};
use crate::data::project_rules::{critical_flow_example, joined, tests_example};
use crate::data::skills::{catalog, target};
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::list_page::search_field;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, spinner};

pub(super) struct Row {
    /// Shown over the row that starts a group.
    pub heading: Option<SharedString>,
    pub key: String,
    pub icon: &'static str,
    pub title: SharedString,
    pub text: SharedString,
    pub meta: SharedString,
}

impl Skills {
    fn rows(&self, cx: &Context<Self>) -> Vec<Row> {
        match self.section {
            Section::Library => self
                .filtered(cx)
                .into_iter()
                .map(|skill| Row {
                    heading: None,
                    key: skill.name.clone(),
                    icon: "file-text",
                    title: skill.name.clone().into(),
                    text: skill.description.clone().into(),
                    meta: target_names(&skill.target_agents).into(),
                })
                .collect(),
            Section::Rules => self
                .rules
                .iter()
                .map(|rule| Row {
                    heading: None,
                    key: rule.name.clone(),
                    icon: "shield-check",
                    title: rule.title.clone().into(),
                    text: rule
                        .body
                        .lines()
                        .find(|line| !line.trim().is_empty())
                        .unwrap_or_default()
                        .to_string()
                        .into(),
                    meta: if rule.paths.is_empty() {
                        cx.t("skills.rules.wholeProject")
                    } else {
                        joined(&rule.paths).into()
                    },
                })
                .collect(),
            Section::Testing => self.testing_rows(cx),
            Section::Detected => self
                .detections
                .iter()
                .map(|item| Row {
                    heading: None,
                    key: format!("{}:{}", item.root_kind, item.relative_path),
                    icon: "file-text",
                    title: item.title.clone().into(),
                    text: item.relative_path.clone().into(),
                    meta: cx.t_with("skills.detected.itemCount", &Args::count(item.count as i64)),
                })
                .collect(),
            Section::Catalog => catalog()
                .into_iter()
                .map(|(skill, title, description)| Row {
                    heading: None,
                    key: skill.name.clone(),
                    icon: "workflow",
                    title: cx.t(title),
                    text: cx.t(description),
                    meta: target_names(&skill.target_agents).into(),
                })
                .collect(),
        }
    }

    /// The key picked, or the first row's.
    pub(super) fn picked_key(&self, cx: &Context<Self>) -> Option<String> {
        let rows = self.rows(cx);
        self.picked
            .clone()
            .filter(|key| rows.iter().any(|row| &row.key == key))
            .or_else(|| Some(rows.into_iter().next()?.key))
    }

    /// A new one is being written: none of the list is it.
    pub(super) fn adding(&self) -> bool {
        match self.section {
            Section::Rules => self
                .rule_form
                .as_ref()
                .is_some_and(|form| form.name.is_empty()),
            Section::Testing => self
                .testing_form
                .as_ref()
                .is_some_and(testing::TestingForm::is_new),
            Section::Library => self
                .form
                .as_ref()
                .is_some_and(|form| !form.editing_existing),
            Section::Detected | Section::Catalog => false,
        }
    }

    fn row(&self, index: usize, row: Row, chosen: bool, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let hover = colors.accent.opacity(0.5);
        let name = match self.section {
            Section::Library => "skills-card",
            Section::Rules => "rules-card",
            Section::Testing => "testing-card",
            Section::Detected => "skills-detection",
            Section::Catalog => "skills-preset",
        };
        // What is being written is saved or cancelled before another is picked.
        let writing = self.writing();
        div()
            .id((name, index))
            .debug_selector(move || format!("{name}-{index}"))
            .flex()
            .flex_none()
            .gap(px(10.0))
            .p(px(10.0))
            .rounded(px(10.0))
            .when(chosen, |line| line.bg(colors.accent))
            .when(writing && !chosen, |line| line.opacity(0.5))
            .when(!writing, |line| {
                line.cursor_pointer()
                    .when(!chosen, |line| line.hover(move |line| line.bg(hover)))
                    .on_click(cx.listener(move |skills, _, _, cx| {
                        skills.picked = Some(row.key.clone());
                        cx.notify();
                    }))
            })
            .child(
                div().flex_none().mt(px(1.0)).child(
                    Icon::new(row.icon)
                        .size(16.0)
                        .color(colors.muted_foreground),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(row.title),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.0))
                            .text_color(colors.muted_foreground)
                            .child(row.text),
                    )
                    .when(!row.meta.is_empty(), |text| {
                        text.child(
                            div()
                                .mt(px(3.0))
                                .truncate()
                                .text_size(px(11.0))
                                .text_color(colors.muted_foreground)
                                .child(row.meta),
                        )
                    }),
            )
            .into_any_element()
    }

    pub(super) fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        let picked = self.picked_key(cx).filter(|_| !self.adding());
        let rows: Vec<AnyElement> = self
            .rows(cx)
            .into_iter()
            .enumerate()
            .flat_map(|(index, mut row)| {
                let chosen = picked.as_ref() == Some(&row.key);
                let heading = row.heading.take().map(|text| group_heading(text, cx));
                heading.into_iter().chain([self.row(index, row, chosen, cx)])
            })
            .collect();
        let tools = match self.section {
            Section::Library => Some(self.library_tools(cx)),
            Section::Rules => Some(self.rules_tools(cx)),
            Section::Testing => Some(self.testing_tools(cx)),
            Section::Detected | Section::Catalog => None,
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .children(tools.map(|tools| {
                div()
                    .flex_none()
                    .px(px(14.0))
                    .pt(px(14.0))
                    .pb(px(10.0))
                    .child(tools)
            }))
            .child(
                div()
                    .id("skills-list")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(8.0))
                    .pb(px(10.0))
                    .when(
                        matches!(self.section, Section::Detected | Section::Catalog),
                        |list| list.pt(px(8.0)),
                    )
                    .children(rows),
            )
            .into_any_element()
    }

    /// Writing is off: no task, or something already being written.
    pub(super) fn blocked(&self) -> bool {
        self.busy || self.loading || !self.can_write() || self.writing()
    }

    fn library_tools(&self, cx: &mut Context<Self>) -> AnyElement {
        let blocked = self.blocked();
        div()
            .flex()
            .flex_col()
            .gap(px(9.0))
            .child(search_field("skills-search", self.search.clone(), cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(
                        Button::new("skills-new")
                            .size(ButtonSize::Sm)
                            .disabled(blocked)
                            .on_click(
                                cx.listener(|skills, _, window, cx| skills.open_new(window, cx)),
                            )
                            .child(Icon::new("plus").size(14.0))
                            .child(cx.t("skills.newSkill")),
                    )
                    .child(
                        Button::new("skills-import")
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .current(self.importing)
                            .disabled(blocked)
                            .on_click(cx.listener(|skills, _, window, cx| {
                                skills.toggle_import(cx);
                                if skills.importing {
                                    let url = skills.github_url.read(cx);
                                    window.focus(&gpui::Focusable::focus_handle(url, cx), cx);
                                }
                            }))
                            .child(Icon::new("download").size(14.0))
                            .child(cx.t("skills.github.open")),
                    ),
            )
            .when(self.importing && !blocked, |tools| {
                tools.child(self.import_field(cx))
            })
            .into_any_element()
    }

    /// The folder's address on GitHub, asked only when importing.
    fn import_field(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let blank = self.github_url.read(cx).text().trim().is_empty();
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(10.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(crate::ui::surface_edge(cx.theme()))
            .bg(colors.muted.opacity(0.4))
            .child(
                div()
                    .debug_selector(|| "skills-github-url".into())
                    .flex()
                    .items_center()
                    .h(px(30.0))
                    .px(px(9.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.popover)
                    .text_size(px(12.0))
                    .child(div().flex_1().min_w_0().child(self.github_url.clone())),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .line_height(px(16.0))
                    .text_color(colors.muted_foreground)
                    .child(cx.t("skills.github.urlHint")),
            )
            .child(
                div().flex().child(
                    Button::new("skills-github-preview")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .disabled(blank)
                        .on_click(cx.listener(|skills, _, _, cx| skills.preview_import(cx)))
                        .child(cx.t("skills.github.previewImport")),
                ),
            )
            .into_any_element()
    }

    fn rules_tools(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let blocked = self.blocked();
        let example = |id: &'static str, key: &'static str, tests: bool, cx: &mut Context<Self>| {
            Button::new(id)
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Xs)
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
            .flex()
            .flex_col()
            .items_start()
            .gap(px(7.0))
            .child(
                Button::new("rules-new")
                    .size(ButtonSize::Sm)
                    .disabled(blocked)
                    .on_click(cx.listener(|skills, _, window, cx| {
                        skills.open_rule(ProjectRule::default(), window, cx)
                    }))
                    .child(Icon::new("plus").size(14.0))
                    .child(cx.t("skills.rules.new")),
            )
            .child(
                div()
                    .mt(px(3.0))
                    .text_size(px(11.0))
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
            ))
            .into_any_element()
    }

    /// A side with nothing to show: an icon and why.
    pub(super) fn nothing(
        &self,
        icon: &'static str,
        text: SharedString,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let colors = &cx.theme().colors;
        div()
            .debug_selector(|| "skills-nothing".into())
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(px(13.0))
            .p(px(30.0))
            .text_center()
            .text_color(colors.muted_foreground)
            .child(if self.loading {
                spinner("skills-loading", 24.0).into_any_element()
            } else {
                Icon::new(icon).size(28.0).into_any_element()
            })
            .child(
                div()
                    .max_w(px(380.0))
                    .text_size(px(12.5))
                    .line_height(px(20.0))
                    .child(if self.loading {
                        cx.t("skills.loading")
                    } else {
                        text
                    }),
            )
    }
}

fn group_heading(text: SharedString, cx: &Context<Skills>) -> AnyElement {
    div()
        .flex_none()
        .px(px(10.0))
        .pt(px(12.0))
        .pb(px(5.0))
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(cx.theme().colors.muted_foreground)
        .child(text)
        .into_any_element()
}

/// "Claude · Codex"
fn target_names(targets: &[String]) -> String {
    let names: Vec<String> = targets.iter().map(|id| target(id).0).collect();
    names.join(" · ")
}
