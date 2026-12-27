//! The team column's foot, as Synara 2.3's Mates sidebar: one line to the
//! connectors. "Parar todos os agentes…" (asked first: it stops the running
//! work, what ended and the conversations stay) and "Pausar agentes" moved
//! to the app's Agentes menu; paused, the faces dim and a strip over the
//! field says so (`room_paused`).

use dcc_core::domain::agent_guide::GUIDE_AGENT_ID;
use dcc_tauri::agent_triggers::TriggerChange;
use gpui::{AnyElement, App, Context, FontWeight, IntoElement, div, prelude::*, px};

use super::{AgentPage, AgentPageEvent};
use crate::data::agent_place::on_machine;
use crate::data::agents::AgentState;
use crate::data::desktop_api::DesktopApi;
use crate::data::machine_care::{change_triggers, triggers_of};
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::theme::tailwind as tw;
use crate::ui::{
    Button, ButtonVariant, Dialog, Icon, Toaster, Tooltip, dialog_footer, dialog_header,
};

/// The machine whose team Agentes shows, by id and name; none for this
/// computer's. The menu bar's "Pausar agentes" is about that team, and says
/// whose it is.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct TeamOnScreen(pub Option<(String, String)>);

impl gpui::Global for TeamOnScreen {}

impl TeamOnScreen {
    pub(crate) fn get(cx: &App) -> Option<(String, String)> {
        cx.try_global::<Self>().and_then(|shown| shown.0.clone())
    }
}

/// Whether no trigger or routine wakes the team of `place` now.
pub(crate) fn paused_on(place: Option<&str>, cx: &App) -> bool {
    let guide = guide_of(place);
    triggers_of(&guide, cx).is_some_and(|(triggers, _)| triggers.paused())
}

/// Pauses the team of `place`, or lets it go again (`api`: this
/// computer's).
pub(crate) fn set_paused_on(
    place: Option<&str>,
    paused: bool,
    api: Option<DesktopApi>,
    cx: &mut App,
) {
    let change = TriggerChange::Pause { on: paused };
    change_triggers(&guide_of(place), change, api, cx);
}

/// Who a change to the whole team is said to: its Coordinator, who is
/// always there.
fn guide_of(place: Option<&str>) -> String {
    match place {
        Some(machine) => on_machine(machine, GUIDE_AGENT_ID),
        None => GUIDE_AGENT_ID.to_string(),
    }
}

impl AgentPage {
    /// The team's conversations with a turn at work now.
    pub(crate) fn running_sessions(&self, cx: &App) -> Vec<String> {
        let mut sessions: Vec<String> = self
            .team(cx)
            .iter()
            .flat_map(|agent| agent.sessions.iter())
            .filter(|session| session.state == AgentState::Working)
            .map(|session| session.session_id.clone())
            .collect();
        sessions.sort();
        sessions.dedup();
        sessions
    }

    /// The foot: one line, "MCP conectado" with a green dot while a
    /// connector is on, else "Conectores"; it opens Configurações ›
    /// Conectores. Stopping and pausing live in the app's Agentes menu
    /// (`app::agents_menu`) and each agent's menu (`team_menu`).
    pub(super) fn team_foot(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let on = self.connectors_on.unwrap_or(0);
        let green = tw::GREEN_500.hsla();
        let line = div()
            .id("team-connectors")
            .debug_selector(|| "team-connectors".into())
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(30.0))
            .px(px(8.0))
            .rounded(px(8.0))
            .cursor_pointer()
            .text_size(px(12.0))
            .text_color(colors.muted_foreground)
            .hover(move |row| row.bg(colors.accent.opacity(0.6)))
            .on_click(cx.listener(|page, _, _, cx| {
                cx.emit(match page.place.clone() {
                    Some(machine) => AgentPageEvent::OpenMachineConnectors(machine),
                    None => AgentPageEvent::OpenConnectors,
                })
            }))
            .child(
                div()
                    .relative()
                    .child(Icon::new("plug").size(13.0))
                    .when(on > 0, |plug| {
                        plug.child(
                            div()
                                .debug_selector(|| "team-connectors-on".into())
                                .absolute()
                                .top(px(-2.0))
                                .right(px(-3.0))
                                .size(px(6.0))
                                .rounded_full()
                                .bg(green),
                        )
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if on > 0 {
                        colors.foreground
                    } else {
                        colors.muted_foreground
                    })
                    .min_w_0()
                    .truncate()
                    .child(match self.machine(cx) {
                        Some(team) => cx.t_with(
                            "agents.computers.connectors",
                            &super::team_computers::machine_args(&team.name),
                        ),
                        None if on > 0 => cx.t("agents.team.mcpOn"),
                        None => cx.t("agents.team.connectors"),
                    }),
            )
            .child(Icon::new("chevron-right").size(12.0));
        let tip = if on > 0 {
            cx.t_with("agents.team.connectorsTip", &Args::count(on as i64))
        } else {
            cx.t("agents.team.connectorsNone")
        };
        div()
            .mt(px(8.0))
            .pt(px(8.0))
            .border_t_1()
            .border_color(colors.border.opacity(0.7))
            .child(Tooltip::text("team-connectors-tip", line, tip).fill())
            .into_any_element()
    }

    /// How many connectors are on, on the computer on screen, read once (and again when Agentes
    /// opens).
    pub(crate) fn read_connectors(&self, cx: &mut Context<Self>) {
        let Some(api) = self.place_api() else {
            return;
        };
        let place = self.place.clone();
        cx.spawn(async move |page, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { api.connectors() })
                .await;
            if let Ok(list) = read {
                let on = list
                    .iter()
                    .filter(|item| item.bindings.iter().any(|binding| binding.enabled))
                    .count();
                let _ = page.update(cx, |page, cx| {
                    // Another computer may be on screen by now.
                    if page.place == place {
                        page.connectors_on = Some(on);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// "Parar todos os agentes?", asked before it stops anything.
    pub(super) fn stop_all_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.confirm_stop_all {
            return None;
        }
        let close = cx.entity().downgrade();
        Some(
            Dialog::new("team-stop-all-confirm", move |_, cx| {
                let _ = close.update(cx, |page, cx| {
                    page.confirm_stop_all = false;
                    cx.notify();
                });
            })
            .close_button(false)
            .child(dialog_header(
                cx.t("agents.team.stopAllTitle"),
                Some(cx.t("agents.team.stopAllBody")),
                cx,
            ))
            .child(dialog_footer(
                [
                    Button::new("team-stop-all-cancel")
                        .variant(ButtonVariant::Outline)
                        .on_click(cx.listener(|page, _, _, cx| {
                            page.confirm_stop_all = false;
                            cx.notify();
                        }))
                        .child(cx.t("agents.editor.cancel"))
                        .into_any_element(),
                    Button::new("team-stop-all-ok")
                        .variant(ButtonVariant::Destructive)
                        .on_click(cx.listener(|page, _, _, cx| page.stop_all(cx)))
                        .child(cx.t("agents.team.stopAll"))
                        .into_any_element(),
                ],
                cx,
            ))
            .into_any_element(),
        )
    }

    /// Every running turn of the team stops.
    pub(crate) fn stop_all(&mut self, cx: &mut Context<Self>) {
        self.confirm_stop_all = false;
        cx.notify();
        let sessions = self.running_sessions(cx);
        let Some(api) = self.place_api() else {
            Toaster::error(cx.t("native.desktopClosed"), cx);
            return;
        };
        cx.spawn(async move |_, cx| {
            let failed = cx
                .background_executor()
                .spawn(async move {
                    sessions
                        .iter()
                        .filter(|session| api.abort(session).is_err())
                        .count()
                })
                .await;
            if failed > 0 {
                cx.update(|cx| {
                    Toaster::error(
                        cx.t_with("agents.team.stopAllFailed", &Args::count(failed as i64)),
                        cx,
                    )
                });
            }
        })
        .detach();
    }
}
