//! "Só como tela" on Este Mac's page (T3; mockup trilho, screen 2): with it
//! on this Mac starts no agent and new tasks go to a machine. Read with the
//! machines; turned on only when a machine is there to take the tasks.

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};

use super::super::Settings;
use super::view::card;
use crate::data::screen_only::ScreenOnly;
use crate::theme::ActiveTheme;
use crate::ui::{Switch, Toaster};

impl Settings {
    pub(super) fn load_screen_only(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.general.api() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { api.screen_only() })
                .await;
            let _ = this.update(cx, |settings, cx| {
                if let Ok(read) = read
                    && settings.connections.machines.screen_only != read
                {
                    settings.connections.machines.screen_only = read;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn set_screen_only(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(api) = self.general.api() else {
            return;
        };
        let machines = &self.connections.machines;
        let machine = machines
            .screen_only
            .machine
            .clone()
            .filter(|id| machines.list.iter().any(|machine| &machine.id == id))
            .or_else(|| machines.list.first().map(|machine| machine.id.clone()));
        let value = ScreenOnly { on, machine };
        let before = std::mem::replace(&mut self.connections.machines.screen_only, value.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let saved = cx
                .background_executor()
                .spawn(async move { api.set_screen_only(&value) })
                .await;
            let _ = this.update(cx, |settings, cx| {
                if let Err(error) = saved {
                    settings.connections.machines.screen_only = before;
                    Toaster::error(error.to_string(), cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The switch's card on Este Mac's page.
    pub(super) fn screen_only_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let machines = &self.connections.machines;
        let state = &machines.screen_only;
        let target = state
            .machine
            .as_ref()
            .and_then(|id| machines.list.iter().find(|machine| &machine.id == id))
            .or(machines.list.first());
        let body = match (state.on, target) {
            (_, None) => {
                "Adicione uma máquina primeiro: é nela que as tarefas vão rodar.".to_string()
            }
            (true, Some(machine)) => format!(
                "Este Mac não roda agentes. As tarefas novas vão para {}.",
                machine.name
            ),
            (false, Some(machine)) => format!(
                "Ligado, este Mac não roda agentes e as tarefas novas vão para {}. Bom quando \
                 a memória daqui não dá conta.",
                machine.name
            ),
        };
        let entity = cx.entity().downgrade();
        let can = target.is_some() || state.on;
        card(cx)
            .debug_selector(|| "screen-only-card".into())
            .px(px(16.0))
            .py(px(14.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(24.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.foreground)
                            .child("Só como tela"),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(colors.muted_foreground)
                            .child(body),
                    ),
            )
            .child(
                Switch::new("screen-only-switch", state.on)
                    .disabled(!can)
                    .on_toggle(move |on, _, cx| {
                        let _ = entity.update(cx, |settings, cx| settings.set_screen_only(on, cx));
                    }),
            )
            .into_any_element()
    }
}
