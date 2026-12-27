//! In place of the field, a machine that cannot be written to: it does not
//! answer (Orca's `BotServerOutageCard`: nothing is kept to send later), or
//! its DCC is older than the teams. One is never said for the other (Orca
//! `7ddf094a426`).

use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::room::{RoomEvent, TeamRoom};
use super::team_computers::machine_args;
use crate::data::machine_lists::Reach;
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, Toaster, pulse_spinner};

impl TeamRoom {
    /// The card, or nothing while the field can be used.
    pub(super) fn computer_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let team = self.machine(cx)?;
        let away = team.reach == Reach::Away;
        if !away && !team.is_old() {
            return None;
        }
        let args = machine_args(&team.name);
        let (icon, title, body) = if away {
            ("wifi-off", "awayTitle", "awayBody")
        } else {
            ("server", "oldTitle", "oldBody")
        };
        let title = cx.t_with(&format!("agents.computers.{title}"), &args);
        let body = cx.t(&format!("agents.computers.{body}"));
        let reconnect = away.then(|| {
            Button::new("room-reconnect")
                .size(ButtonSize::Xs)
                .disabled(self.reconnecting)
                .on_click(cx.listener(|room, _, _, cx| room.reconnect(cx)))
                .when(self.reconnecting, |button| {
                    button.child(pulse_spinner("room-reconnecting", 12.0))
                })
                .child(cx.t("agents.computers.reconnect"))
        });
        let see = Button::new("room-see-machine")
            .variant(if away {
                ButtonVariant::Outline
            } else {
                ButtonVariant::Default
            })
            .size(ButtonSize::Xs)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(RoomEvent::OpenMachines)))
            .child(cx.t("agents.computers.seeMachine"));
        let colors = cx.theme().colors.clone();
        let words = |text: SharedString| div().min_w_0().child(text);
        Some(
            div()
                .flex_none()
                .px(px(24.0))
                .pt(px(8.0))
                .pb(px(14.0))
                .child(
                    div()
                        .debug_selector(|| "room-computer-card".into())
                        .mx_auto()
                        .w_full()
                        .max_w(px(super::room_composer::MAX_WIDTH))
                        .flex()
                        .items_start()
                        .gap(px(12.0))
                        .px(px(16.0))
                        .py(px(14.0))
                        .rounded(px(18.0))
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.card)
                        .child(
                            div()
                                .flex_none()
                                .size(px(30.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(9.0))
                                .bg(colors.muted)
                                .child(Icon::new(icon).size(15.0).color(colors.muted_foreground)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    words(title)
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(colors.foreground),
                                )
                                .child(
                                    words(body)
                                        .text_size(px(12.0))
                                        .text_color(colors.muted_foreground),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(8.0))
                                        .pt(px(8.0))
                                        .children(reconnect)
                                        .child(see),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    /// "Reconectar": the machine is asked again now.
    fn reconnect(&mut self, cx: &mut Context<Self>) {
        let Some(machine) = self.place.clone().filter(|_| !self.reconnecting) else {
            return;
        };
        self.reconnecting = true;
        cx.notify();
        cx.spawn(async move |room, cx| {
            let reach = cx
                .background_executor()
                .spawn(async move {
                    crate::data::machine_lists::read_now(&machine);
                    crate::data::machine_lists::reach(&machine)
                })
                .await;
            let _ = room.update(cx, |room, cx| {
                room.reconnecting = false;
                if reach == Some(Reach::Online) {
                    room.sidebar
                        .update(cx, |sidebar, cx| sidebar.reload_now(cx));
                } else {
                    let name = super::team_computers::name_of(room.machine(cx));
                    Toaster::error(
                        cx.t_with("agents.computers.stillAway", &machine_args(&name)),
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }
}
