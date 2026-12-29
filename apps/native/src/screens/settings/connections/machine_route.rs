//! "Rota SSH" on a machine's page (E4): with DCC's key reaching it by SSH,
//! a task's ports open on this Mac. Kept when "Adicionar servidor" pairs
//! the machine; given here for one paired by link or before.

use crate::i18n::{heard, say, say_with};
use std::collections::HashMap;

use gpui::{AnyElement, Context, Entity, FontWeight, SharedString, div, prelude::*, px};

use super::super::Settings;
use super::view::card;
use crate::theme::ActiveTheme;
use crate::ui::text_input::TextInput;
use crate::ui::{Button, ButtonSize, ButtonVariant, Toaster};

#[derive(Default)]
pub(in crate::screens::settings) struct Routes {
    /// Each machine's address; `None` when it has none.
    pub(in crate::screens::settings) read: HashMap<String, Option<String>>,
    pub(in crate::screens::settings) saving: bool,
}

impl Settings {
    pub(in crate::screens::settings) fn load_ssh_routes(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.general.api() else {
            return;
        };
        let missing: Vec<String> = self
            .connections
            .machines
            .list
            .iter()
            .map(|machine| machine.id.clone())
            .filter(|id| !self.connections.machines.routes.read.contains_key(id))
            .collect();
        if missing.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move {
                    missing
                        .into_iter()
                        .filter_map(|id| Some((id.clone(), api.machine_ssh(&id).ok()?)))
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |settings, cx| {
                settings.connections.machines.routes.read.extend(read);
                cx.notify();
            });
        })
        .detach();
    }

    fn save_ssh_route(&mut self, id: String, forget: bool, cx: &mut Context<Self>) {
        let Some(api) = self.general.api() else {
            return;
        };
        let field: Entity<TextInput> = self.connections.ssh_field.clone();
        let typed = field.read(cx).text().trim().to_string();
        if (!forget && typed.is_empty()) || self.connections.machines.routes.saving {
            return;
        }
        self.connections.machines.routes.saving = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let asked = id.clone();
            let saved = cx
                .background_executor()
                .spawn(async move {
                    if forget {
                        api.forget_machine_ssh(&asked).map(|_| None)
                    } else {
                        api.set_machine_ssh(&asked, &typed)
                    }
                })
                .await;
            let _ = this.update(cx, |settings, cx| {
                settings.connections.machines.routes.saving = false;
                match saved {
                    Ok(address) => {
                        if address.is_some() {
                            field.update(cx, |input, cx| input.set_text(String::new(), cx));
                            Toaster::success(say("machines.route.saved"), cx);
                        }
                        settings
                            .connections
                            .machines
                            .routes
                            .read
                            .insert(id, address);
                    }
                    Err(error) => Toaster::error(heard(&error.to_string()), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(test)]
    pub(in crate::screens::settings) fn ssh_address_for_test(&self, id: &str) -> Option<String> {
        self.ssh_address(id)
    }

    /// The address, for the page's badges.
    pub(super) fn ssh_address(&self, id: &str) -> Option<String> {
        self.connections
            .machines
            .routes
            .read
            .get(id)
            .cloned()
            .flatten()
    }

    pub(super) fn ssh_route_card(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let routes = &self.connections.machines.routes;
        let saving = routes.saving;
        let address = self.ssh_address(id);
        let id = id.to_string();
        let title = div()
            .text_size(px(13.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(colors.foreground)
            .child(say("machines.route.title"));
        let body = |text: String| {
            div()
                .text_size(px(12.5))
                .text_color(colors.muted_foreground)
                .child(text)
        };
        let content = match address {
            Some(address) => div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(16.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(title)
                        .child(body(say_with(
                            "machines.route.on",
                            &[("address", &address)],
                        ))),
                )
                .child(
                    Button::new(SharedString::from(format!("machine-ssh-forget-{id}")))
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .text_size(12.0)
                        .disabled(saving)
                        .on_click(cx.listener(move |settings, _, _, cx| {
                            settings.save_ssh_route(id.clone(), true, cx)
                        }))
                        .child(say("machines.route.forget")),
                ),
            None => div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(title)
                .child(body(say("machines.route.hint").into()))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().flex_1().child(self.connections.ssh_field.clone()))
                        .child(
                            Button::new(SharedString::from(format!("machine-ssh-save-{id}")))
                                .variant(ButtonVariant::Outline)
                                .size(ButtonSize::Sm)
                                .text_size(12.0)
                                .disabled(saving)
                                .on_click(cx.listener(move |settings, _, _, cx| {
                                    settings.save_ssh_route(id.clone(), false, cx)
                                }))
                                .child(if saving {
                                    say("machines.common.checking")
                                } else {
                                    say("machines.route.use")
                                }),
                        ),
                ),
        };
        card(cx)
            .debug_selector(|| "machine-ssh-route".into())
            .px(px(16.0))
            .py(px(14.0))
            .child(content)
            .into_any_element()
    }
}
