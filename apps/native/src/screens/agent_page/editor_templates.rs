//! "Usar um modelo" on "Novo agente" (Synara #2661): a menu beside the
//! title with the templates of `dcc_core::domain::agent_templates`
//! (Frontend, Backend, QA, Docs, Mobile), "Time de código · N", which makes
//! the members not there yet, and "Em branco". A template fills only what
//! the person has not changed (`editor_fill`); the agent has no code of its
//! own.

use dcc_core::domain::agent_templates::{AGENT_TEMPLATES, CODE_TEAM, template_draft};
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};

use super::editor::AgentEditor;
use super::editor_fill::{Identity, fill};
use super::editor_role::blank_agent;
use crate::agent::AgentAvatarView;
use crate::i18n::{Args, Translate};
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, Menu, MenuAlign, MenuEntry, MenuItem};

impl AgentEditor {
    /// What the blank form holds.
    pub(crate) fn blank_identity() -> Identity {
        let blank = blank_agent();
        Identity {
            name: blank.name,
            role: blank.role,
            extra: blank.extra_instructions,
            kickoff: blank.kickoff_prompt,
            avatar: Some(blank.avatar),
        }
    }

    /// The form's identity as it stands.
    pub(crate) fn identity_now(&self, cx: &gpui::App) -> Identity {
        Identity {
            name: self.name.read(cx).text().to_string(),
            role: self.role.read(cx).text().to_string(),
            extra: self.extra.read(cx).text().to_string(),
            kickoff: self.kickoff.read(cx).text().to_string(),
            avatar: Some(self.avatar.clone()),
        }
    }

    /// What `template` fills (`None`: blank).
    fn template_identity(template: Option<&'static str>, cx: &gpui::App) -> Identity {
        let Some((id, draft)) = template.and_then(|id| {
            let name = cx.t(&format!("agents.templates.{id}.name"));
            template_draft(id, &name).map(|draft| (id, draft))
        }) else {
            return Self::blank_identity();
        };
        // Synara's split: "O que faz" is one line of the person's language;
        // the template's guidance goes to the instructions, sent each turn.
        Identity {
            name: draft.name,
            role: cx.t(&format!("agents.templates.{id}.does")).to_string(),
            extra: draft.role,
            kickoff: draft.kickoff_prompt,
            avatar: Some(draft.avatar),
        }
    }

    /// Fills the editor from `template` (`None`: "Em branco"), leaving what
    /// the person changed.
    pub(crate) fn apply_template(
        &mut self,
        template: Option<&'static str>,
        cx: &mut Context<Self>,
    ) {
        self.template = template;
        self.team = false;
        let next = Self::template_identity(template, cx);
        let (form, filled) = fill(&self.identity_now(cx), &self.filled, &next);
        self.filled = filled;
        self.name
            .update(cx, |input, cx| input.set_text(form.name, cx));
        self.role
            .update(cx, |area, cx| area.set_text(&form.role, cx));
        self.extra
            .update(cx, |area, cx| area.set_text(&form.extra, cx));
        self.kickoff
            .update(cx, |area, cx| area.set_text(&form.kickoff, cx));
        if let Some(avatar) = form.avatar {
            self.avatar = avatar;
        }
        self.fill_paths(cx);
        cx.notify();
    }

    /// The code team's members not in the team yet, by template id.
    pub(crate) fn team_missing(&self, cx: &gpui::App) -> Vec<&'static str> {
        CODE_TEAM
            .iter()
            .copied()
            .filter(|id| {
                let name = cx.t(&format!("agents.templates.{id}.name"));
                !self
                    .teammates
                    .iter()
                    .any(|(_, taken, _)| taken.trim().eq_ignore_ascii_case(name.trim()))
            })
            .collect()
    }

    /// "Usar um modelo ▾": each template with its face, the code team and
    /// "Em branco".
    pub(super) fn template_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let editor = cx.entity().downgrade();
        let picked = (!self.team).then_some(self.template).flatten();
        let team_on = self.team;
        let missing = self.team_missing(cx).len();
        let rows: Vec<(&'static str, SharedString, SharedString)> = AGENT_TEMPLATES
            .iter()
            .map(|id| {
                (
                    *id,
                    cx.t(&format!("agents.templates.{id}.name")),
                    cx.t(&format!("agents.templates.{id}.short")),
                )
            })
            .collect();
        let heading = cx.t("agents.newAgent.templateHint");
        let team_label = cx.t_with("agents.templates.team", &Args::count(missing as i64));
        let blank = (
            cx.t("agents.newAgent.blank"),
            cx.t("agents.newAgent.blankDetail"),
        );
        Menu::dropdown(
            "agent-editor-templates",
            {
                let label = cx.t("agents.newAgent.useTemplate");
                move |_| {
                    Button::new("agent-editor-templates-button")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(label)
                                .child(Icon::new("chevron-down").size(12.0)),
                        )
                        .into_any_element()
                }
            },
            move |_, _| {
                let mut entries = vec![MenuEntry::Label(heading.clone())];
                for (id, name, short) in &rows {
                    let (editor, id) = (editor.clone(), *id);
                    let face = template_draft(id, name).map(|draft| {
                        AgentAvatarView::new(
                            SharedString::from(format!("agent-editor-template-face-{id}")),
                            &draft.avatar,
                            None,
                            18.0,
                        )
                    });
                    let mut item = MenuItem::new(name.clone(), move |_, cx| {
                        let _ = editor.update(cx, |editor, cx| editor.apply_template(Some(id), cx));
                    })
                    .detail(short.clone())
                    .trailing(if picked == Some(id) { "✓" } else { "" });
                    if let Some(face) = face {
                        item = item.leading(face);
                    }
                    entries.push(MenuEntry::Item(item));
                }
                if missing > 0 {
                    entries.push(MenuEntry::Separator);
                    let editor = editor.clone();
                    entries.push(MenuEntry::Item(
                        MenuItem::new(team_label.clone(), move |_, cx| {
                            let _ = editor.update(cx, |editor, cx| {
                                editor.team = true;
                                cx.notify();
                            });
                        })
                        .leading(team_faces())
                        .trailing(if team_on { "✓" } else { "" }),
                    ));
                }
                entries.push(MenuEntry::Separator);
                let editor = editor.clone();
                entries.push(MenuEntry::Item(
                    MenuItem::new(blank.0.clone(), move |_, cx| {
                        let _ = editor.update(cx, |editor, cx| editor.apply_template(None, cx));
                    })
                    .detail(blank.1.clone()),
                ));
                entries
            },
        )
        .align(MenuAlign::End)
        .min_width(270.0)
        .into_any_element()
    }
}

/// The code team's faces, a little over each other.
fn team_faces() -> AnyElement {
    div()
        .flex()
        .items_center()
        .children(
            CODE_TEAM
                .iter()
                .filter_map(|id| template_draft(id, id))
                .enumerate()
                .map(|(index, draft)| {
                    div()
                        .when(index > 0, |face| face.ml(px(-6.0)))
                        .child(AgentAvatarView::new(
                            SharedString::from(format!("agent-editor-team-face-{index}")),
                            &draft.avatar,
                            None,
                            16.0,
                        ))
                        .into_any_element()
                }),
        )
        .into_any_element()
}
