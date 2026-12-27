//! "Um PR, um Revisor" on the triggers' card (`sidebar::whose_turn`): where
//! each trigger holds, who answers for the rest today, and the question
//! before a repository passes from one computer to another.

use dcc_core::domain::agent_trigger::Trigger;
use dcc_tauri::agent_triggers::TriggerChange;
use gpui::{AnyElement, App, Context, FontWeight, SharedString, div, prelude::*, px};

use super::AgentPage;
use super::team_computers::machine_args;
use crate::data::agent_place::machine_of;
use crate::data::agents::AgentRecord;
use crate::data::machine_care::change_triggers;
use crate::data::machine_lists::Reach;
use crate::data::trigger_changes::in_order;
use crate::i18n::{Args, Translate};
use crate::screens::sidebar::Sidebar;
use crate::screens::sidebar::whose_turn::Elsewhere;
use crate::theme::ActiveTheme;
use crate::theme::tailwind as tw;
use crate::ui::{Button, ButtonSize, ButtonVariant, Toaster};

/// "Checkout", "Checkout e Site", "Checkout, Site e Loja".
fn listed(names: &[String], cx: &App) -> String {
    let and = cx.t("agents.triggers.turn.and");
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} {and} {last}", first.join(", ")),
    }
}

/// A computer inside the sentences: "deste Mac", "para a VPS".
struct Said {
    /// "deste Mac", "da VPS"
    of: String,
    /// "este Mac", "a VPS"
    to: String,
}

fn said(agent_id: &str, sidebar: &Sidebar, cx: &App) -> Said {
    let Some(machine) = machine_of(agent_id) else {
        let mac = cfg!(target_os = "macos");
        let key = |what: &str| {
            let place = if mac { "here" } else { "hereOther" };
            cx.t(&format!("agents.triggers.turn.{place}.{what}"))
                .to_string()
        };
        return Said {
            of: key("of"),
            to: key("to"),
        };
    };
    let name = sidebar
        .machine_team(machine)
        .map(|team| team.name.clone())
        .unwrap_or_default();
    let args = machine_args(&name);
    Said {
        of: cx.t_with("agents.triggers.turn.of", &args).to_string(),
        to: cx.t_with("agents.triggers.turn.to", &args).to_string(),
    }
}

/// The sentence's key for who answers: the Reviewer, or an agent by name.
fn who(trigger: Trigger, what: &str) -> String {
    let who = if trigger.reviewer_only() {
        "reviewer"
    } else {
        "agent"
    };
    format!("agents.triggers.turn.{what}.{who}")
}

fn names(other: &Elsewhere) -> Vec<String> {
    other
        .repositories
        .iter()
        .map(|(_, name)| name.clone())
        .collect()
}

fn args_of(other: &Elsewhere, sidebar: &Sidebar, cx: &App) -> Args {
    let names = names(other);
    Args::count(names.len() as i64)
        .with("projects", listed(&names, cx))
        .with("agent", other.agent_name.clone())
        .with("of", said(&other.agent_id, sidebar, cx).of)
}

/// Under the trigger's name: what it does, or — for an agent of a machine —
/// where it holds; then who answers for the other projects today.
pub(super) fn hint(
    agent: &AgentRecord,
    trigger: Trigger,
    on: bool,
    sidebar: &Sidebar,
    cx: &App,
) -> SharedString {
    let turn = sidebar.whose_turn(agent, trigger, cx);
    let there = machine_of(&agent.id).is_some();
    let mut lines: Vec<String> = Vec::new();
    if there && !turn.holds.is_empty() {
        let args = Args::default().with("projects", listed(&turn.holds, cx));
        lines.push(cx.t_with("agents.triggers.turn.holds", &args).to_string());
    } else if there && on && !trigger.by_repository() {
        let args = Args::default().with("of", said(&agent.id, sidebar, cx).of);
        lines.push(cx.t_with("agents.triggers.turn.tasks", &args).to_string());
    } else if !there || turn.elsewhere.is_empty() {
        let does = format!("agents.triggers.{}.hint", trigger.id());
        lines.push(cx.t(&does).to_string());
    }
    for other in &turn.elsewhere {
        let args = args_of(other, sidebar, cx);
        lines.push(cx.t_with(&who(trigger, "elsewhere"), &args).to_string());
        // Its last reading counts while it does not answer.
        let away = machine_of(&other.agent_id)
            .and_then(|machine| sidebar.machine_team(machine))
            .filter(|team| team.reach == Reach::Away);
        if let Some(team) = away {
            let args = machine_args(&team.name);
            lines.push(cx.t_with("agents.triggers.turn.away", &args).to_string());
        }
    }
    lines.join(" ").into()
}

impl AgentPage {
    /// A trigger's switch: on, it asks first when another computer answers
    /// for one of the agent's projects.
    pub(super) fn switch_trigger(
        &mut self,
        agent: &AgentRecord,
        trigger: Trigger,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        self.passing = None;
        let sidebar = self.sidebar.read(cx);
        if !on {
            let back = sidebar.give_turn_back(agent, trigger, cx);
            let change = TriggerChange::Switch { trigger, on };
            change_triggers(&agent.id, change, self.api.clone(), cx);
            if !back.is_empty() {
                // Its own switch went; a machine that did not hear is told.
                in_order(back, self.api.clone(), cx, |went, cx| {
                    if let Err(error) = went {
                        let args = Args::default().with("error", error.to_string());
                        Toaster::error(cx.t_with("agents.triggers.turn.notBack", &args), cx);
                    }
                });
            }
        } else if sidebar.whose_turn(agent, trigger, cx).elsewhere.is_empty() {
            self.take_turn(agent, trigger, cx);
        } else {
            self.passing = Some((agent.id.clone(), trigger));
        }
        cx.notify();
    }

    fn take_turn(&mut self, agent: &AgentRecord, trigger: Trigger, cx: &mut Context<Self>) {
        self.passing = None;
        let changes = self.sidebar.read(cx).take_turn(agent, trigger, cx);
        in_order(changes, self.api.clone(), cx, |went, cx| {
            if let Err(error) = went {
                let args = Args::default().with("error", error.to_string());
                Toaster::error(cx.t_with("agents.triggers.turn.failed", &args), cx);
            }
        });
        cx.notify();
    }

    /// "Passar o Checkout para a VPS?", under the triggers.
    pub(super) fn pass_box(
        &self,
        agent: &AgentRecord,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (id, trigger) = self.passing.as_ref()?;
        if *id != agent.id {
            return None;
        }
        let trigger = *trigger;
        let sidebar = self.sidebar.read(cx);
        let elsewhere = sidebar.whose_turn(agent, trigger, cx).elsewhere;
        if elsewhere.is_empty() {
            return None;
        }
        let projects: Vec<String> = elsewhere.iter().flat_map(names).collect();
        let title = cx.t_with(
            "agents.triggers.turn.pass",
            &Args::count(projects.len() as i64)
                .with("projects", listed(&projects, cx))
                .with("to", said(&agent.id, sidebar, cx).to),
        );
        let stops = elsewhere
            .iter()
            .map(|other| {
                let args = args_of(other, sidebar, cx);
                cx.t_with(&who(trigger, "stops"), &args).to_string()
            })
            .chain([cx.t(&who(trigger, "why")).to_string()])
            .collect::<Vec<_>>()
            .join(" ");
        let colors = cx.theme().colors.clone();
        let agent = agent.clone();
        let amber = tw::AMBER_500.hsla();
        Some(
            div()
                .debug_selector(|| "agent-trigger-pass".into())
                .flex()
                .items_center()
                .gap(px(10.0))
                .p(px(12.0))
                .rounded(px(10.0))
                .bg(amber.opacity(0.10))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_color(colors.foreground)
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(SharedString::from(stops)),
                )
                .child(
                    Button::new("agent-trigger-pass-no")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(|page, _, _, cx| {
                            page.passing = None;
                            cx.notify();
                        }))
                        .child(cx.t("agents.triggers.turn.notNow")),
                )
                .child(
                    Button::new("agent-trigger-pass-yes")
                        .size(ButtonSize::Sm)
                        .on_click(
                            cx.listener(move |page, _, _, cx| page.take_turn(&agent, trigger, cx)),
                        )
                        .child(cx.t("agents.triggers.turn.yes")),
                )
                .into_any_element(),
        )
    }
}
