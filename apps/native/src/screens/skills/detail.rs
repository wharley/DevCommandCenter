//! What is picked in the list, whole: a skill with its instructions, a rule
//! with where it applies and its check, a file the agents read, or a preset
//! of the catalog; under it, what can be done with it.

use dcc_core::domain::project_rules::{ProjectRule, RULES_DIR};
use dcc_infra::skills::SkillRecord;
use dcc_infra::skills_context::SkillContextDetection;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::{Section, Skills};
use crate::data::project_rules::joined;
use crate::data::skills::{catalog, target};
use crate::i18n::{Args, Translate};
use crate::theme::{ActiveTheme, fonts};
use crate::ui::{Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Icon};

/// `.skills-target-badges`
fn target_badges(targets: &[String], cx: &Context<Skills>) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .flex()
        .flex_wrap()
        .gap(px(5.0))
        .children(targets.iter().map(|id| {
            div()
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(6.0))
                .bg(colors.muted)
                .text_size(px(11.0))
                .text_color(colors.muted_foreground)
                .child(target(id).0)
        }))
        .into_any_element()
}

pub(super) fn title(text: SharedString, description: SharedString, cx: &Context<Skills>) -> AnyElement {
    div()
        .child(
            div()
                .text_size(px(20.0))
                .line_height(px(27.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text),
        )
        .when(!description.is_empty(), |head| {
            head.child(
                div()
                    .mt(px(4.0))
                    .text_size(px(13.0))
                    .text_color(cx.theme().colors.muted_foreground)
                    .child(description),
            )
        })
        .into_any_element()
}

/// The instructions as written.
pub(super) fn block(text: &str, mono: bool, cx: &Context<Skills>) -> AnyElement {
    div()
        .px(px(15.0))
        .py(px(13.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(crate::ui::surface_edge(cx.theme()))
        .bg(cx.theme().colors.muted.opacity(0.4))
        .text_size(px(12.5))
        .line_height(px(20.5))
        .when(mono, |block| {
            block.font_family(fonts::MONO).text_size(px(12.0))
        })
        .child(text.to_string())
        .into_any_element()
}

pub(super) fn path(text: String, cx: &Context<Skills>) -> AnyElement {
    div()
        .font_family(fonts::MONO)
        .text_size(px(11.0))
        .text_color(cx.theme().colors.muted_foreground)
        .child(text)
        .into_any_element()
}

pub(super) fn hint(text: SharedString, cx: &Context<Skills>) -> AnyElement {
    div()
        .text_size(px(12.0))
        .line_height(px(19.0))
        .text_color(cx.theme().colors.muted_foreground)
        .child(text)
        .into_any_element()
}

/// A small label over its text.
pub(super) fn labelled(label: SharedString, text: String, cx: &Context<Skills>) -> AnyElement {
    div()
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(label),
        )
        .child(div().mt(px(3.0)).child(path(text, cx)))
        .into_any_element()
}

pub(super) fn column(parts: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .children(parts)
        .into_any_element()
}

impl Skills {
    pub(super) fn detail(&self, cx: &mut Context<Self>) -> AnyElement {
        let key = self.picked_key(cx).filter(|_| !self.loading);
        match self.section {
            Section::Library => {
                let skill = self
                    .skills
                    .iter()
                    .find(|skill| Some(&skill.name) == key.as_ref());
                match skill.cloned() {
                    Some(skill) => self.skill_detail(skill, cx),
                    None => self.no_skill(cx),
                }
            }
            Section::Rules => {
                let rule = self
                    .rules
                    .iter()
                    .find(|rule| Some(&rule.name) == key.as_ref());
                match rule.cloned() {
                    Some(rule) => self.rule_detail(rule, cx),
                    None => self
                        .nothing("shield-check", cx.t("skills.rules.empty"), cx)
                        .into_any_element(),
                }
            }
            Section::Testing => self.testing_detail(key.as_deref(), cx),
            Section::Detected => {
                let item = self
                    .detections
                    .iter()
                    .find(|item| Some(format!("{}:{}", item.root_kind, item.relative_path)) == key);
                match item.cloned() {
                    Some(item) => self.detection_detail(&item, cx),
                    None => self
                        .nothing("folder-search", cx.t("skills.detected.empty"), cx)
                        .into_any_element(),
                }
            }
            Section::Catalog => {
                let preset = catalog()
                    .into_iter()
                    .find(|(skill, ..)| Some(&skill.name) == key.as_ref());
                match preset {
                    Some((skill, title, description)) => {
                        self.preset_detail(skill, cx.t(title), cx.t(description), cx)
                    }
                    None => self
                        .nothing("workflow", cx.t("skills.catalog.hint"), cx)
                        .into_any_element(),
                }
            }
        }
    }

    fn no_skill(&self, cx: &mut Context<Self>) -> AnyElement {
        let searching = !self.search.read(cx).text().trim().is_empty();
        let text = cx.t(if searching {
            "skills.design.noResults"
        } else {
            "skills.emptyList"
        });
        self.nothing("file-text", text, cx)
            .when(searching && !self.loading, |side| {
                side.child(
                    Button::new("skills-clear-search")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(|skills, _, _, cx| skills.clear_search(cx)))
                        .child(cx.t("skills.design.clearSearch")),
                )
            })
            .into_any_element()
    }

    /// "Editar" and "Excluir".
    pub(super) fn actions(
        &self,
        ids: [&'static str; 2],
        edit: impl Fn(&mut Self, &mut gpui::Window, &mut Context<Self>) + 'static,
        delete: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let red = cx.theme().colors.destructive;
        let blocked = self.blocked();
        div()
            .flex()
            .flex_1()
            .items_center()
            .justify_between()
            .child(
                Button::new(ids[0])
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .disabled(blocked)
                    .on_click(cx.listener(move |skills, _, window, cx| edit(skills, window, cx)))
                    .child(Icon::new("pencil").size(13.0))
                    .child(cx.t("skills.edit")),
            )
            .child(
                Button::new(ids[1])
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .text_color(red)
                    .hover_text_color(red)
                    .disabled(blocked)
                    .on_click(cx.listener(move |skills, _, _, cx| delete(skills, cx)))
                    .child(Icon::new("trash-2").size(13.0))
                    .child(cx.t("skills.delete")),
            )
            .into_any_element()
    }

    fn skill_detail(&self, skill: SkillRecord, cx: &mut Context<Self>) -> AnyElement {
        let mut parts = vec![
            title(
                skill.name.clone().into(),
                skill.description.clone().into(),
                cx,
            ),
            target_badges(&skill.target_agents, cx),
        ];
        if skill.disable_model_invocation {
            parts.push(
                div()
                    .flex()
                    .child(Badge::new(
                        cx.t("skills.slashOnlyBadge"),
                        BadgeVariant::Outline,
                    ))
                    .into_any_element(),
            );
        }
        if !skill.body.trim().is_empty() {
            parts.push(block(skill.body.trim(), true, cx));
        }
        if let Some(url) = skill.source_url.clone() {
            parts.push(
                div()
                    .id("skills-origin")
                    .text_size(px(12.0))
                    .text_color(cx.theme().colors.accent_calm)
                    .cursor_pointer()
                    .on_click(move |_, _, cx| cx.open_url(&url))
                    .child(cx.t("skills.github.importedFrom"))
                    .into_any_element(),
            );
        }
        parts.push(path(
            format!(".devcommandcenter/skills/{}/", skill.name),
            cx,
        ));
        let name = skill.name.clone();
        let foot = self.actions(
            ["skills-edit", "skills-delete"],
            move |skills, window, cx| skills.open_edit(skill.clone(), window, cx),
            move |skills, cx| skills.delete(name.clone(), cx),
            cx,
        );
        self.side("skills-detail", column(parts), Some(foot), cx)
    }

    fn rule_detail(&self, rule: ProjectRule, cx: &mut Context<Self>) -> AnyElement {
        let mut parts = vec![title(rule.title.clone().into(), "".into(), cx)];
        if !rule.body.trim().is_empty() {
            parts.push(block(rule.body.trim(), false, cx));
        }
        let applies = if rule.paths.is_empty() {
            cx.t("skills.rules.wholeProject").to_string()
        } else {
            joined(&rule.paths)
        };
        parts.push(labelled(cx.t("skills.rules.appliesTo"), applies, cx));
        if rule.has_check() {
            let when = if rule.when_changed.is_empty() {
                &rule.paths
            } else {
                &rule.when_changed
            };
            let when = if when.is_empty() {
                cx.t("skills.rules.wholeProject").to_string()
            } else {
                joined(when)
            };
            parts.push(labelled(
                cx.t("skills.rules.checked"),
                format!("{when} → {}", joined(&rule.requires_changed)),
                cx,
            ));
        }
        parts.push(path(format!("{RULES_DIR}/{}.md", rule.name), cx));
        parts.push(hint(cx.t("skills.rules.intro"), cx));
        let gone = rule.clone();
        let foot = self.actions(
            ["rules-edit", "rules-delete"],
            move |skills, window, cx| skills.open_rule(rule.clone(), window, cx),
            move |skills, cx| skills.delete_rule(&gone, cx),
            cx,
        );
        self.side("rules-detail", column(parts), Some(foot), cx)
    }

    fn detection_detail(&self, item: &SkillContextDetection, cx: &mut Context<Self>) -> AnyElement {
        let behavior = match item.kind.as_str() {
            "dcc_source" => "dccSource",
            "instructions_file" => "instructionsFile",
            "claude_skills" => "claudeSkills",
            "cursor_rules" => "cursorRules",
            "codex_skills" => "codexSkills",
            "grok_skills" => "grokSkills",
            _ => "generic",
        };
        let count = |key: &str, count: usize, variant: BadgeVariant| {
            Badge::new(cx.t_with(key, &Args::count(count as i64)), variant)
        };
        let badges = div()
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .child(count(
                "skills.detected.itemCount",
                item.count,
                BadgeVariant::Outline,
            ))
            .when(item.managed_count > 0, |badges| {
                badges.child(count(
                    "skills.detected.managedBadge",
                    item.managed_count,
                    BadgeVariant::Secondary,
                ))
            })
            .when(item.external_count > 0, |badges| {
                badges.child(count(
                    "skills.detected.externalBadge",
                    item.external_count,
                    BadgeVariant::Outline,
                ))
            })
            .into_any_element();
        let root = cx.t(if item.root_kind == "project_root" {
            "skills.detected.projectRoot"
        } else {
            "skills.detected.worktreeRoot"
        });
        let parts = vec![
            title(
                item.title.clone().into(),
                cx.t(&format!("skills.detected.behavior.{behavior}")),
                cx,
            ),
            badges,
            labelled(root, item.relative_path.clone(), cx),
            hint(cx.t("skills.detected.hint"), cx),
        ];
        self.side("skills-detected", column(parts), None, cx)
    }

    fn preset_detail(
        &self,
        skill: SkillRecord,
        name: SharedString,
        description: SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let installed = self.skills.iter().any(|item| item.name == skill.name);
        let parts = vec![
            title(name, description, cx),
            target_badges(&skill.target_agents, cx),
            hint(cx.t("skills.catalog.hint"), cx),
            block(&skill.body, true, cx),
        ];
        let foot = Button::new("skills-preset-use")
            .size(ButtonSize::Sm)
            .disabled(self.blocked())
            .on_click(cx.listener(move |skills, _, window, cx| {
                skills.open_catalog(skill.clone(), window, cx)
            }))
            .child(cx.t(if installed {
                "skills.catalog.update"
            } else {
                "skills.design.usePreset"
            }))
            .into_any_element();
        self.side("skills-preset", column(parts), Some(foot), cx)
    }
}
