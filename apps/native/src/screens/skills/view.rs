//! The page's frame: the title with the project and task, why it is only
//! read when it is, the four sections, then the section's list and what is
//! picked in it — or the form that writes it.

use gpui::{AnyElement, Context, FontWeight, Render, SharedString, Window, div, prelude::*, px};

use super::{Section, Skills};
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::list_page::{list_page, page_head};
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon};

impl Skills {
    /// The form of the section on screen: a rule's in Regras, a skill's in
    /// the library and the catalog. It waits while another is looked at.
    pub(super) fn writing(&self) -> bool {
        match self.section {
            Section::Rules => self.rule_form.is_some(),
            Section::Testing => self.testing_form.is_some(),
            Section::Library | Section::Catalog => self.form.is_some(),
            Section::Detected => false,
        }
    }

    fn navigation(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let count = |value: usize| -> SharedString {
            if self.loading {
                "—".into()
            } else {
                value.to_string().into()
            }
        };
        let tabs = [
            (
                Section::Library,
                "sparkles",
                cx.t("skills.design.library"),
                count(self.skills.len()),
            ),
            (
                Section::Rules,
                "shield-check",
                cx.t("skills.rules.tab"),
                count(self.rules.len()),
            ),
            (
                Section::Testing,
                "circle-check-big",
                cx.t("skills.testing.tab"),
                count(self.testing.testing.flows.len()),
            ),
            (
                Section::Detected,
                "folder-search",
                cx.t("skills.detected.title"),
                count(self.detections.len()),
            ),
            (
                Section::Catalog,
                "workflow",
                cx.t("skills.catalog.title"),
                crate::data::skills::catalog().len().to_string().into(),
            ),
        ];
        let buttons = tabs.into_iter().map(|(section, icon, label, count)| {
            let pressed = self.section == section;
            let hover = colors.accent.opacity(0.5);
            div()
                .id(("skills-section", section as usize))
                .debug_selector(move || format!("skills-section-{}", section as usize))
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(8.0))
                .text_size(px(12.5))
                .cursor_pointer()
                .map(|button| {
                    if pressed {
                        button.bg(colors.accent).font_weight(FontWeight::MEDIUM)
                    } else {
                        button
                            .text_color(colors.muted_foreground)
                            .hover(move |button| button.bg(hover))
                    }
                })
                .on_click(cx.listener(move |skills, _, _, cx| skills.set_section(section, cx)))
                .child(Icon::new(icon).size(13.0))
                .child(label)
                .child(
                    div()
                        .opacity(0.65)
                        .text_size(px(10.5))
                        .font_features(crate::ui::tabular_nums())
                        .child(count),
                )
                .into_any_element()
        });
        div()
            .flex()
            .flex_wrap()
            .flex_none()
            .items_center()
            .gap(px(4.0))
            .px(px(20.0))
            .py(px(9.0))
            .border_b_1()
            .border_color(crate::ui::surface_edge(cx.theme()))
            .children(buttons)
            .child(
                div().ml_auto().flex_none().child(
                    Button::new("skills-refresh")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::IconSm)
                        .disabled(self.loading || self.busy)
                        .on_click(cx.listener(|skills, _, _, cx| skills.refresh(cx)))
                        .child(Icon::new("refresh-cw").size(14.0)),
                ),
            )
            .into_any_element()
    }

    /// A form or a picked item: what scrolls, over its actions.
    pub(super) fn side(
        &self,
        id: &'static str,
        content: AnyElement,
        foot: Option<AnyElement>,
        cx: &Context<Self>,
    ) -> AnyElement {
        div()
            .debug_selector(move || id.into())
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                div()
                    .id(id)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(32.0))
                    .py(px(22.0))
                    .child(div().max_w(px(700.0)).child(content)),
            )
            .children(foot.map(|foot| {
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(32.0))
                    .py(px(12.0))
                    .border_t_1()
                    .border_color(crate::ui::surface_edge(cx.theme()))
                    .child(foot)
            }))
            .into_any_element()
    }
}

impl Render for Skills {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let head = page_head(cx.t("skills.title"), cx.t("skills.design.subtitle"), cx)
            .children(self.selectors(cx))
            .into_any_element();
        if self.root.is_none() {
            let colors = &cx.theme().colors;
            return div()
                .debug_selector(|| "skills-page".into())
                .size_full()
                .flex()
                .flex_col()
                .bg(colors.background)
                .text_color(colors.foreground)
                .child(head)
                .child(self.nothing("folder-search", cx.t("skills.selectProject"), cx))
                .into_any_element();
        }
        let mut above = vec![head];
        above.extend(self.read_only_strip(cx));
        above.push(self.navigation(cx));
        // Nothing written yet: one question for the whole page.
        if self.section == Section::Testing && !self.writing() && self.testing_is_blank() {
            let colors = &cx.theme().colors;
            return div()
                .debug_selector(|| "skills-page".into())
                .size_full()
                .flex()
                .flex_col()
                .bg(colors.background)
                .text_color(colors.foreground)
                .children(above)
                .child(self.testing_empty(cx))
                .into_any_element();
        }
        let list = self.list(cx);
        let detail = if !self.writing() {
            self.detail(cx)
        } else if self.section == Section::Rules {
            let Some(form) = self.rule_form.take() else {
                return div().into_any_element();
            };
            let content = self.rule_body(&form, window, cx);
            self.rule_form = Some(form);
            let foot = self.rule_footer(cx);
            self.side("rules-form", content, Some(foot), cx)
        } else if self.section == Section::Testing {
            let Some(form) = self.testing_form.take() else {
                return div().into_any_element();
            };
            let content = self.testing_body(&form, window, cx);
            self.testing_form = Some(form);
            let foot = self.testing_footer(cx);
            self.side("testing-form", content, Some(foot), cx)
        } else {
            let Some(form) = self.form.take() else {
                return div().into_any_element();
            };
            let content = self.form_body(&form, window, cx);
            let foot = self.form_footer(&form, cx);
            self.form = Some(form);
            self.side("skills-form", content, Some(foot), cx)
        };
        div()
            .size_full()
            .child(list_page("skills-page", above, list, detail, window, cx))
            .children(self.send_dialog(cx))
            .into_any_element()
    }
}
