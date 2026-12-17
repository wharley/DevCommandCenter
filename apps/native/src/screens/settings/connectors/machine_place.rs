//! Conectores on a machine (`docs/mockups/conectores-na-maquina.html`,
//! local): the head's "Este Mac | <máquina>" (only while there is a
//! machine), and the same page then lists, adds and signs in to that
//! machine's connectors through its channel; its agents only get those (the
//! gateway runs where the agent runs). This Mac's connectors the machine
//! lacks show as "Copiar deste Mac": their addresses and scopes go, never a
//! sign-in (a refresh token rotates, so one login on two computers drops a
//! side). A machine with none yet gets the whole list when it is prepared
//! (`bring_mac_connectors`). Signing in there is `machine_sign_in_all`.

use std::collections::{HashMap, HashSet};

use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::super::Settings;
use crate::data::connectors::Integration;
use crate::data::desktop_api::{ApiError, DesktopApi};
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, Toaster};

/// Where the page is, and what of this Mac it needs there.
#[derive(Default)]
pub(in crate::screens::settings) struct Place {
    /// The machine the page shows; none is this computer.
    pub machine: Option<String>,
    /// This Mac's connectors, read when a machine is chosen.
    pub mac: Vec<Integration>,
    /// Those of them signed in with an app the person registered here
    /// (Slack's Client ID and Secret), which goes along to the machine.
    pub own_apps: HashSet<String>,
    pub copying: bool,
    /// Each machine's connectors that came from this Mac, by name:
    /// Preparar's "Lista de conectores".
    pub brought: HashMap<String, Vec<String>>,
    /// "Entrar em todos" (or one "Entrar") while it runs.
    pub run: Option<super::machine_sign_in_all::Run>,
}

/// This Mac's connectors the machine has not got (by address), the ones a
/// copy can bring: remote servers only (a command here may not exist there).
pub(super) fn to_copy<'a>(mac: &'a [Integration], machine: &[Integration]) -> Vec<&'a Integration> {
    mac.iter()
        .filter(|integration| integration.definition.transport.kind == "http")
        .filter(|integration| {
            let url = integration.url();
            url.is_some() && !machine.iter().any(|there| there.url() == url)
        })
        .collect()
}

/// Creates each on the machine, without a key, and turns it on. How many
/// went, or where it stopped. Blocking.
fn copy(machine: &DesktopApi, items: &[Integration]) -> (usize, Option<String>) {
    let mut copied = 0;
    for integration in items {
        let definition = &integration.definition;
        let Some(url) = integration.url() else {
            continue;
        };
        let made = machine
            .create_connector(&definition.display_name, url, None)
            .and_then(|made| {
                if let Some(scopes) = &integration.scopes {
                    machine.set_connector_scopes(&made.definition.id, scopes)?;
                }
                // The same mark as here, not a letter.
                if let Some(logo) = &integration.logo {
                    machine.set_connector_logo(&made.definition.id, Some(logo))?;
                }
                machine.activate_connector(&made)?;
                // Tried at once there: one needing its sign-in shows so,
                // "Precisa entrar", never as connected.
                let _ = machine.test_connector(&made.definition.id);
                Ok(())
            });
        match made {
            Ok(()) => copied += 1,
            Err(error) => return (copied, Some(error.to_string())),
        }
    }
    (copied, None)
}

/// A strip over the list (`.strip` of the mockup): its mark, what it is,
/// a line under it, and its button.
pub(super) fn strip(
    selector: &'static str,
    background: gpui::Hsla,
    mark: AnyElement,
    title: SharedString,
    line: SharedString,
    button: AnyElement,
    cx: &gpui::App,
) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .debug_selector(move || selector.into())
        .flex()
        .items_center()
        .gap(px(12.0))
        .rounded(px(10.0))
        .px(px(12.0))
        .py(px(10.0))
        .bg(background)
        .child(mark)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .child(title),
                )
                .child(
                    div()
                        .mt(px(1.0))
                        .text_size(px(11.5))
                        .text_color(colors.muted_foreground)
                        .child(line),
                ),
        )
        .child(button)
        .into_any_element()
}

impl Settings {
    /// Where the page's connectors live: the chosen machine's DCC, else
    /// this computer's.
    pub(super) fn connectors_api(&self) -> Option<DesktopApi> {
        let api = self.general.api()?;
        Some(match self.connectors.place.machine.as_deref() {
            Some(machine) => api.on_machine(machine),
            None => api,
        })
    }

    /// Preparar's "Lista de conectores": a machine with no connector yet
    /// gets this Mac's list (addresses and scopes, no sign-in); after that a
    /// new one here shows as "Copiar deste Mac" there, and one removed there
    /// is not brought back.
    pub(in crate::screens::settings) fn bring_mac_connectors(
        &mut self,
        machine_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(mac) = self.general.api() else {
            return;
        };
        let machine = mac.on_machine(machine_id);
        let id = machine_id.to_string();
        cx.spawn(async move |this, cx| {
            let names = cx
                .background_executor()
                .spawn(async move {
                    let here = mac.connectors().ok()?;
                    let mut there = machine.connectors().ok()?;
                    if there.is_empty() {
                        let items: Vec<Integration> =
                            to_copy(&here, &there).into_iter().cloned().collect();
                        let _ = copy(&machine, &items);
                        there = machine.connectors().ok()?;
                    }
                    Some(
                        there
                            .iter()
                            .filter(|integration| {
                                super::machine_sign_in_all::twin(integration, &here).is_some()
                            })
                            .map(|integration| integration.definition.display_name.clone())
                            .collect::<Vec<_>>(),
                    )
                })
                .await;
            let _ = this.update(cx, |settings, cx| {
                if let Some(names) = names {
                    settings.connectors.place.brought.insert(id.clone(), names);
                }
                if settings.connectors.place.machine.as_deref() == Some(id.as_str()) {
                    settings.load_connectors(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The chosen machine's name, for the page's lines.
    pub(super) fn connectors_machine_name(&self) -> Option<String> {
        let machine = self.connectors.place.machine.as_deref()?;
        Some(self.machine_display_name(machine))
    }

    /// Another place was chosen: its connectors are read, and this Mac's
    /// for the copy and the apps that go along.
    pub fn set_connectors_place(
        &mut self,
        machine: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let place = &mut self.connectors.place;
        if place.machine == machine || place.run.is_some() {
            return;
        }
        place.machine = machine.clone();
        place.mac.clear();
        place.own_apps.clear();
        self.connectors.integrations = None;
        self.connectors.managed = None;
        self.load_connectors(cx);
        if machine.is_some() {
            self.load_mac_connectors(cx);
        }
        cx.notify();
    }

    fn load_mac_connectors(&mut self, cx: &mut Context<Self>) {
        let api = self.general.api();
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move {
                    let api = api.ok_or(ApiError::DesktopClosed)?;
                    let mac = api.connectors()?;
                    // Asked of this computer only; the machine never sees
                    // the app until a sign-in there uses it.
                    let own_apps = mac
                        .iter()
                        .filter(|integration| integration.url().is_some())
                        .filter(|integration| {
                            matches!(api.own_client(&integration.definition.id), Ok(Some(_)))
                        })
                        .map(|integration| integration.definition.id.clone())
                        .collect::<HashSet<_>>();
                    Ok::<_, ApiError>((mac, own_apps))
                })
                .await;
            let _ = this.update(cx, |settings, cx| {
                let (mac, own_apps) = read.unwrap_or_default();
                settings.connectors.place.mac = mac;
                settings.connectors.place.own_apps = own_apps;
                cx.notify();
            });
        })
        .detach();
    }

    /// "Este Mac | <máquina>" beside the title; nothing without a machine.
    pub(in crate::screens::settings) fn connectors_place_segments(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.connections.machines.list.is_empty() {
            return None;
        }
        let colors = cx.theme().colors.clone();
        let places = self.place_segments(
            "connectors-place",
            self.connectors.place.machine.clone(),
            std::rc::Rc::new(|settings, id, cx| settings.set_connectors_place(id, cx)),
            cx,
        );
        Some(
            div()
                .debug_selector(|| "connectors-place".into())
                .flex()
                .items_center()
                .gap(px(2.0))
                .p(px(3.0))
                .rounded(px(10.0))
                .bg(colors.muted)
                .children(places)
                .into_any_element(),
        )
    }

    /// "Conectores da <máquina>. O login de cada um fica guardado só na …".
    pub(super) fn connectors_host_note(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let name = self.connectors_machine_name()?;
        let colors = cx.theme().colors.clone();
        Some(
            div()
                .debug_selector(|| "connectors-host-note".into())
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(px(11.0))
                .text_color(colors.muted_foreground)
                .child(Icon::new("server").size(12.0).color(colors.muted_foreground))
                .child(cx.t_with(
                    "settings.connectors.machine.here",
                    &Args::default().with("machine", name),
                ))
                .into_any_element(),
        )
    }

    /// "Linear está no seu Mac e não na VPS [Copiar deste Mac]".
    pub(super) fn connectors_copy_offer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let name = self.connectors_machine_name()?;
        let place = &self.connectors.place;
        let Some(Ok(there)) = &self.connectors.integrations else {
            return None;
        };
        let missing = to_copy(&place.mac, there);
        if missing.is_empty() {
            return None;
        }
        let locale = cx.global::<crate::i18n::I18n>().locale();
        let names: Vec<String> = missing
            .iter()
            .map(|integration| integration.definition.display_name.clone())
            .collect();
        let title = cx.t_with(
            "settings.connectors.machine.missing",
            &Args::count(names.len() as i64)
                .with("names", super::view::joined(&names, locale))
                .with("machine", name),
        );
        let colors = cx.theme().colors.clone();
        let button = Button::new("connectors-copy-run")
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .text_size(12.0)
            .disabled(place.copying)
            .on_click(cx.listener(|settings, _, _, cx| settings.copy_connectors(cx)))
            .child(cx.t(if place.copying {
                "settings.connectors.machine.copying"
            } else {
                "settings.connectors.machine.copy"
            }))
            .into_any_element();
        Some(strip(
            "connectors-copy",
            colors.muted,
            Icon::new("laptop")
                .size(16.0)
                .color(colors.muted_foreground)
                .into_any_element(),
            title,
            cx.t("settings.connectors.machine.missingHint"),
            button,
            cx,
        ))
    }

    fn copy_connectors(&mut self, cx: &mut Context<Self>) {
        let (Some(machine), Some(Ok(there)), Some(name)) = (
            self.connectors_api(),
            self.connectors.integrations.as_ref(),
            self.connectors_machine_name(),
        ) else {
            return;
        };
        let items: Vec<Integration> = to_copy(&self.connectors.place.mac, there)
            .into_iter()
            .cloned()
            .collect();
        let total = items.len();
        self.connectors.place.copying = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (copied, error) = cx
                .background_executor()
                .spawn(async move { copy(&machine, &items) })
                .await;
            let _ = this.update(cx, |settings, cx| {
                settings.connectors.place.copying = false;
                match error {
                    None => Toaster::success(
                        cx.t_with(
                            "settings.connectors.machine.copied",
                            &Args::count(copied as i64).with("machine", name),
                        ),
                        cx,
                    ),
                    Some(error) => Toaster::error_with(
                        cx.t_with(
                            "settings.connectors.machine.copyFailed",
                            &Args::default()
                                .with("done", copied.to_string())
                                .with("total", total.to_string())
                                .with("machine", name),
                        ),
                        error,
                        cx,
                    ),
                }
                settings.load_connectors(cx);
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn integration(id: &str, kind: &str, url: Option<&str>) -> Integration {
        let mut integration = Integration::default();
        integration.definition.id = id.into();
        integration.definition.display_name = id.into();
        integration.definition.transport.kind = kind.into();
        integration.definition.transport.url = url.map(str::to_string);
        integration
    }

    #[test]
    fn only_remote_servers_the_machine_lacks_are_copied() {
        let mac = [
            integration("slack", "http", Some("https://mcp.slack.com/mcp")),
            integration("linear", "http", Some("https://mcp.linear.app/mcp")),
            integration("local", "stdio", None),
        ];
        let machine = [integration("l2", "http", Some("https://mcp.linear.app/mcp"))];
        let ids: Vec<&str> = to_copy(&mac, &machine)
            .iter()
            .map(|integration| integration.definition.id.as_str())
            .collect();
        assert_eq!(ids, ["slack"]);
    }
}
