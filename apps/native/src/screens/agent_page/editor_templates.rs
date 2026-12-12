//! "Ou comece de" on "Novo agente": a template from
//! `dcc_core::domain::agent_templates` (Frontend, Backend, QA, Docs,
//! Mobile) that fills the name, "O que faz" (one line), its guidance as the
//! instructions, what a call asks first and the mascot, or "Time de código · 3", which makes Frontend, Backend and QA at
//! once (the ones not there yet). Everything stays the person's to change
//! before creating; the agent has no code of its own.

use dcc_core::domain::agent_templates::{AGENT_TEMPLATES, CODE_TEAM, template_draft};
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::editor::AgentEditor;
use super::editor_role::blank_agent;
use crate::agent::AgentAvatarView;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;

impl AgentEditor {
    /// Fills the editor from `template` (`None`: blank).
    pub(crate) fn apply_template(
        &mut self,
        template: Option<&'static str>,
        cx: &mut Context<Self>,
    ) {
        self.template = template;
        self.team = false;
        let blank = blank_agent();
        // Synara's split: "O que faz" is one line of the person's language;
        // the template's guidance goes to the instructions, sent each turn
        // with it.
        let (name, role, extra, kickoff, avatar) = match template.and_then(|id| {
            let name = cx.t(&format!("agents.templates.{id}.name"));
            template_draft(id, &name).map(|draft| (id, draft))
        }) {
            Some((id, draft)) => (
                draft.name,
                cx.t(&format!("agents.templates.{id}.does")).to_string(),
                draft.role,
                draft.kickoff_prompt,
                draft.avatar,
            ),
            None => (
                blank.name,
                blank.role,
                blank.extra_instructions,
                blank.kickoff_prompt,
                blank.avatar,
            ),
        };
        self.name.update(cx, |input, cx| input.set_text(name, cx));
        self.role.update(cx, |area, cx| area.set_text(&role, cx));
        self.extra.update(cx, |area, cx| area.set_text(&extra, cx));
        self.kickoff
            .update(cx, |area, cx| area.set_text(&kickoff, cx));
        self.avatar = avatar;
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

    /// "Ou comece de": a chip per template, then the code team.
    pub(super) fn template_chips(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut chips: Vec<AnyElement> = AGENT_TEMPLATES
            .iter()
            .map(|id| {
                let name = cx.t(&format!("agents.templates.{id}.name"));
                let avatar = template_draft(id, &name).map(|draft| draft.avatar);
                let on = !self.team && self.template == Some(*id);
                chip(
                    SharedString::from(format!("agent-editor-template-{id}")),
                    on,
                    avatar
                        .map(|avatar| {
                            vec![
                                AgentAvatarView::new(
                                    SharedString::from(format!("agent-editor-template-face-{id}")),
                                    &avatar,
                                    None,
                                    20.0,
                                )
                                .into_any_element(),
                            ]
                        })
                        .unwrap_or_default(),
                    name,
                    cx,
                )
                .on_click(cx.listener(move |editor, _, _, cx| editor.apply_template(Some(id), cx)))
                .into_any_element()
            })
            .collect();
        let missing = self.team_missing(cx);
        if !missing.is_empty() {
            let faces = CODE_TEAM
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
                            20.0,
                        ))
                        .into_any_element()
                })
                .collect();
            chips.push(
                chip(
                    SharedString::from("agent-editor-team"),
                    self.team,
                    faces,
                    cx.t_with("agents.templates.team", &Args::count(missing.len() as i64)),
                    cx,
                )
                .on_click(cx.listener(|editor, _, _, cx| {
                    editor.team = true;
                    editor.template = None;
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .children(chips)
            .into_any_element()
    }
}

/// A template chip: its face(s) and its name.
fn chip(
    id: SharedString,
    on: bool,
    faces: Vec<AnyElement>,
    label: SharedString,
    cx: &gpui::App,
) -> gpui::Stateful<gpui::Div> {
    let colors = &cx.theme().colors;
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .flex()
        .items_center()
        .gap(px(6.0))
        .pl(px(4.0))
        .pr(px(10.0))
        .py(px(3.0))
        .rounded_full()
        .border_1()
        .border_color(if on { colors.foreground } else { colors.border })
        .bg(if on { colors.accent } else { colors.background })
        .cursor_pointer()
        .hover(|chip| chip.bg(colors.accent))
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(colors.foreground)
        .child(div().flex().items_center().children(faces))
        .child(label)
}
