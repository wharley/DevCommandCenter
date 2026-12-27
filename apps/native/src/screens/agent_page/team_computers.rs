//! The computers of Agentes (Synara's computer filter): with a paired
//! machine, a row of pills over the team picks whose shows, with an amber dot
//! where someone waits on the person and a gray one where the computer does
//! not answer. A machine that is away keeps its last team, dimmed, with when
//! it was read.

use gpui::{AnyElement, App, Context, FontWeight, SharedString, div, prelude::*, px};

use super::AgentPage;
use super::room::TeamRoom;
use crate::data::agents::{AgentRecord, AgentState};
use crate::data::machine_lists::Reach;
use crate::data::machine_places::short;
use crate::data::machine_team::MachineTeam;
use crate::data::time::{parse_ms, relative_time};
use crate::i18n::{Args, I18n, Locale, Translate};
use crate::theme::ActiveTheme;
use crate::theme::tailwind as tw;
use crate::ui::Icon;

/// How much of itself a team not read now shows.
pub(super) const DIMMED: f32 = 0.45;

/// Whether someone of the team waits on the person.
fn waits(agents: &[AgentRecord]) -> bool {
    agents
        .iter()
        .flat_map(|agent| &agent.sessions)
        .any(|session| session.state == AgentState::NeedsYou)
}

/// This computer, as the pills and the conversation's head name it.
pub(crate) fn here(cx: &App) -> SharedString {
    cx.t(if cfg!(target_os = "macos") {
        "agents.computers.here"
    } else {
        "agents.computers.hereOther"
    })
}

/// The machine's name inside a sentence: `machine` as it is, `of`, `on` and
/// `with` after their preposition ("da VPS", "na VPS", "com a VPS Exemplo";
/// a name whose gender is not known goes without the article: "de Servidor
/// de casa").
pub(crate) fn machine_args(name: &str) -> Args {
    let (of, on, with) = said(name);
    // "a VPS", "Servidor de casa".
    let to = of
        .strip_prefix("da ")
        .map_or(name.to_string(), |name| format!("a {name}"));
    Args::default()
        .with("to", to)
        .with("machine", name.to_string())
        .with("of", of)
        .with("on", on)
        .with("with", with)
}

fn said(name: &str) -> (String, String, String) {
    let first = short(name);
    let feminine = ["VPS", "MÁQUINA"].contains(&first.to_uppercase().as_str());
    if feminine {
        (
            format!("da {first}"),
            format!("na {first}"),
            format!("com a {name}"),
        )
    } else {
        (
            format!("de {name}"),
            format!("em {name}"),
            format!("com {name}"),
        )
    }
}

/// The computer beside the agent's name, at the head of the conversation.
pub(super) fn computer_chip(icon: &'static str, name: SharedString, cx: &App) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .debug_selector(|| "room-computer".into())
        .min_w_0()
        .max_w(px(240.0))
        .flex()
        .items_center()
        .gap(px(5.0))
        .h(px(22.0))
        .px(px(8.0))
        .rounded(px(7.0))
        .border_1()
        .border_color(colors.border)
        .text_size(px(11.5))
        .text_color(colors.muted_foreground)
        .child(div().flex_none().child(Icon::new(icon).size(12.0)))
        .child(div().min_w_0().truncate().child(name))
        .into_any_element()
}

struct Pill {
    machine: Option<String>,
    name: SharedString,
    icon: &'static str,
    dot: Option<gpui::Hsla>,
}

impl AgentPage {
    /// The pills; none with no machine paired.
    pub(super) fn computer_pills(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sidebar = self.sidebar.read(cx);
        let machines = sidebar.machine_teams();
        if machines.is_empty() {
            return None;
        }
        let colors = cx.theme().colors.clone();
        let amber = tw::AMBER_500.hsla();
        let gray = colors.muted_foreground.opacity(0.6);
        let mut pills = vec![Pill {
            machine: None,
            name: here(cx),
            icon: "monitor",
            dot: waits(sidebar.agents()).then_some(amber),
        }];
        pills.extend(machines.iter().map(|team| Pill {
            machine: Some(team.machine.clone()),
            name: team.name.clone().into(),
            icon: "server",
            // What waits on a machine that is away cannot be answered now.
            dot: match team.reach {
                Reach::Away => Some(gray),
                _ => waits(team.agents.as_deref().unwrap_or_default()).then_some(amber),
            },
        }));
        // Two share one line, the long name giving way; more go on below.
        let many = pills.len() > 2;
        Some(
            div()
                .debug_selector(|| "team-computers".into())
                .flex()
                .when(many, |row| row.flex_wrap())
                .items_center()
                .gap(px(4.0))
                .px(px(2.0))
                .pb(px(10.0))
                .children(pills.into_iter().enumerate().map(|(index, pill)| {
                    let on = pill.machine == self.place;
                    let machine = pill.machine;
                    div()
                        .id(SharedString::from(format!("team-computer-{index}")))
                        .debug_selector(move || format!("team-computer-{index}"))
                        .when(index == 0, |pill| pill.flex_none())
                        .min_w_0()
                        .max_w_full()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .h(px(24.0))
                        .px(px(7.0))
                        .rounded_full()
                        .border_1()
                        .text_size(px(11.0))
                        .cursor_pointer()
                        .map(|pill| {
                            if on {
                                pill.bg(colors.foreground)
                                    .text_color(colors.background)
                                    .border_color(colors.foreground)
                                    .font_weight(FontWeight::MEDIUM)
                            } else {
                                let hover = colors.accent.opacity(0.6);
                                pill.text_color(colors.muted_foreground)
                                    .border_color(gpui::transparent_black())
                                    .hover(move |style| style.bg(hover))
                            }
                        })
                        .on_click(
                            cx.listener(move |page, _, _, cx| page.open_team(machine.clone(), cx)),
                        )
                        .child(div().flex_none().child(Icon::new(pill.icon).size(12.0)))
                        .child(div().min_w_0().truncate().child(pill.name))
                        .children(pill.dot.map(|color| {
                            div()
                                .debug_selector(move || format!("team-computer-dot-{index}"))
                                .flex_none()
                                .size(px(6.0))
                                .rounded_full()
                                .bg(color)
                        }))
                }))
                .into_any_element(),
        )
    }

    /// Over a machine's team: when it was read, once it does not answer.
    pub(super) fn computer_note(&self, cx: &App) -> Option<AnyElement> {
        let team = self.machine(cx)?;
        let text = match (team.reach, &team.read_at, &team.agents) {
            (Reach::Away, Some(at), Some(_)) => {
                // The column is narrow: "12 min", not "12 minutos".
                let when = relative_time(
                    parse_ms(at)?,
                    chrono::Utc::now().timestamp_millis(),
                    cx.global::<I18n>().locale() == Locale::En,
                )
                .replace("minutos", "min")
                .replace("minutes", "min");
                cx.t_with(
                    "agents.computers.lastRead",
                    &Args::default().with("when", when),
                )
            }
            (Reach::Connecting, _, None) => {
                cx.t_with("agents.computers.asking", &machine_args(&team.name))
            }
            _ => return None,
        };
        Some(
            div()
                .debug_selector(|| "team-computer-note".into())
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(4.0))
                .pb(px(8.0))
                .text_size(px(11.0))
                .text_color(cx.theme().colors.muted_foreground)
                .when(team.reach == Reach::Away, |note| {
                    note.child(Icon::new("wifi-off").size(12.0))
                })
                .child(div().min_w_0().truncate().child(text))
                .into_any_element(),
        )
    }
}

impl TeamRoom {
    /// Whose team the conversation is with; nothing while no machine is
    /// paired.
    pub(super) fn computer(&self, cx: &App) -> Option<AnyElement> {
        if self.sidebar.read(cx).machine_teams().is_empty() {
            return None;
        }
        Some(match self.machine(cx) {
            Some(team) => computer_chip("server", team.name.clone().into(), cx),
            None => computer_chip("monitor", here(cx), cx),
        })
    }
}

/// What the machine is called, for the lines that name it.
pub(super) fn name_of(team: Option<&MachineTeam>) -> String {
    team.map(|team| team.name.clone()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::said;

    #[test]
    fn a_name_of_unknown_gender_goes_without_the_article() {
        assert_eq!(
            said("VPS Exemplo"),
            ("da VPS".into(), "na VPS".into(), "com a VPS Exemplo".into())
        );
        assert_eq!(
            said("Servidor de casa"),
            (
                "de Servidor de casa".into(),
                "em Servidor de casa".into(),
                "com Servidor de casa".into()
            )
        );
    }
}
