//! The team column's foot, as Synara's Mates sidebar: "Parar tudo · 2
//! rodando" while something of the team runs (asked first: it stops the
//! running work, what ended and the conversations stay), and "Pausar
//! agentes", moved down from the conversation's head — Synara's strip holds
//! only the face, the name and the model. Paused, it reads "Retomar
//! agentes" in amber, the faces dim and a strip over the field says so
//! (`room_paused`).

use gpui::{AnyElement, App, Context, FontWeight, IntoElement, div, prelude::*, px};

use super::AgentPage;
use crate::data::agent_triggers::AgentTriggers;
use crate::data::agents::AgentState;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::theme::tailwind as tw;
use crate::ui::{Button, ButtonVariant, Dialog, Icon, Toaster, dialog_footer, dialog_header};

/// Whether no trigger or routine wakes the team now.
pub(crate) fn paused(cx: &App) -> bool {
    cx.try_global::<AgentTriggers>()
        .is_some_and(|triggers| triggers.paused())
}

/// Pauses the team, or lets it go again.
pub(crate) fn set_paused(paused: bool, cx: &mut App) {
    if cx.try_global::<AgentTriggers>().is_some() {
        cx.update_global::<AgentTriggers, _>(|triggers, _| triggers.set_paused(paused));
    }
}

impl AgentPage {
    /// The team's conversations with a turn at work now.
    fn running_sessions(&self, cx: &App) -> Vec<String> {
        let mut sessions: Vec<String> = self
            .sidebar
            .read(cx)
            .agents()
            .iter()
            .flat_map(|agent| agent.sessions.iter())
            .filter(|session| session.state == AgentState::Working)
            .map(|session| session.session_id.clone())
            .collect();
        sessions.sort();
        sessions.dedup();
        sessions
    }

    pub(super) fn team_foot(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let running = self.running_sessions(cx).len();
        let paused = paused(cx);
        let amber = tw::AMBER_600.hsla();
        let row = |id: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.to_string())
                .flex()
                .items_center()
                .gap(px(8.0))
                .h(px(30.0))
                .px(px(8.0))
                .rounded(px(8.0))
                .cursor_pointer()
                .text_size(px(12.0))
                .hover(move |row| row.bg(colors.accent.opacity(0.6)))
        };
        let stop = (running > 0).then(|| {
            row("team-stop-all")
                .text_color(colors.muted_foreground)
                .on_click(cx.listener(|page, _, _, cx| {
                    page.confirm_stop_all = true;
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .size(px(18.0))
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(colors.foreground)
                        .child(div().size(px(6.0)).rounded(px(1.0)).bg(colors.background)),
                )
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.foreground)
                        .child(cx.t("agents.team.stopAll")),
                )
                .child(cx.t_with("agents.team.running", &Args::count(running as i64)))
        });
        let pause = row("team-pause")
            .text_color(if paused {
                amber
            } else {
                colors.muted_foreground
            })
            .when(paused, |row| row.font_weight(FontWeight::MEDIUM))
            .on_click(cx.listener(move |_, _, _, cx| {
                set_paused(!paused, cx);
                cx.notify();
            }))
            .child(Icon::new(if paused { "play" } else { "pause" }).size(13.0))
            .child(cx.t(if paused {
                "agents.room.resume"
            } else {
                "agents.room.pause"
            }));
        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .mt(px(8.0))
            .pt(px(8.0))
            .border_t_1()
            .border_color(colors.border.opacity(0.7))
            .children(stop)
            .child(pause)
            .into_any_element()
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
    fn stop_all(&mut self, cx: &mut Context<Self>) {
        self.confirm_stop_all = false;
        cx.notify();
        let sessions = self.running_sessions(cx);
        let Some(api) = self.api.clone() else {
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
