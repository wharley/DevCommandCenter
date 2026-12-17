//! Where a terminal's shell runs (`docs/mockups/tarefa-na-maquina.html`,
//! local): a task's dock names its machine before the tabs; the floating
//! terminal marks each tab "Este Mac" or its machine, and its "+" opens one
//! on this computer or on a machine that answers (Orca's floating terminal
//! stays on this computer; one on a machine is asked for).

use gpui::{AnyElement, App, Context, Window, div, prelude::*, px};

use super::dock::TerminalDock;
use super::tabs::Tab;
use crate::data::machine_places;
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::{Icon, Menu, MenuEntry, MenuItem, Toaster};

impl TerminalDock {
    /// A task's dock on another machine: its name before the tabs.
    pub(super) fn machine_lead(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.floating {
            return None;
        }
        let cwd = self.scope()?.cwd?;
        let (_, place) = machine_places::of_path(&cwd)?;
        Some(
            crate::ui::machine_place::machine_tag(&place, place.name.clone(), 12.0, cx)
                .debug_selector(|| "terminal-machine".into())
                .mr(px(4.0))
                .into_any_element(),
        )
    }

    /// The icon before a floating tab's title: where its shell runs.
    pub(super) fn tab_place_icon(&self, tab: &Tab) -> Option<Icon> {
        if !self.floating {
            return None;
        }
        Some(match &tab.machine {
            Some(_) => Icon::new("server").size(12.0).stroke(1.8),
            None => Icon::new("laptop").size(12.0).stroke(1.8),
        })
    }

    /// A floating tab's place, said in its tooltip.
    pub(super) fn tab_place_name(&self, tab: &Tab, cx: &App) -> Option<String> {
        if !self.floating {
            return None;
        }
        Some(match &tab.machine {
            Some(id) => machine_places::of_path(&format!("dcc-machine://{id}/"))
                .map(|(_, place)| place.name)
                .unwrap_or_else(|| cx.t("machinePlace.otherMachine").to_string()),
            None => cx.t("machinePlace.thisMac").to_string(),
        })
    }

    /// The floating terminal's "+" when a machine answers: where the new
    /// shell opens.
    pub(super) fn floating_plus_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.floating {
            return None;
        }
        let machines = machine_places::connected();
        if machines.is_empty() {
            return None;
        }
        let colors = cx.theme().colors.clone();
        let hover = colors.muted.opacity(0.6);
        let trigger = move |_open: bool| {
            div()
                .flex()
                .h(px(28.0))
                .items_center()
                .gap(px(2.0))
                .rounded(px(6.0))
                .px(px(6.0))
                .text_color(colors.muted_foreground)
                .hover(move |style| style.bg(hover))
                .cursor_pointer()
                .debug_selector(|| "terminal-floating-plus".into())
                .child(Icon::new("plus").size(16.0))
                .child(Icon::new("chevron-down").size(11.0))
                .into_any_element()
        };
        let dock = cx.entity().downgrade();
        let heading = cx.t("machinePlace.newTerminalIn");
        let this_mac = cx.t("machinePlace.thisMac");
        Some(
            Menu::dropdown("terminal-floating-places", trigger, move |_, _| {
                let mut entries = vec![
                    MenuEntry::Label(heading.clone()),
                    MenuEntry::from(
                        MenuItem::new(this_mac.clone(), {
                            let dock = dock.clone();
                            move |window, cx| {
                                let _ = dock.update(cx, |dock, cx| dock.add_tab(window, cx));
                            }
                        })
                        .icon(Icon::new("laptop").size(14.0)),
                    ),
                ];
                entries.extend(machines.iter().map(|(id, name)| {
                    let dock = dock.clone();
                    let id = id.clone();
                    MenuEntry::from(
                        MenuItem::new(name.clone(), move |window, cx| {
                            let _ = dock.update(cx, |dock, cx| {
                                dock.add_machine_tab(id.clone(), window, cx)
                            });
                        })
                        .icon(Icon::new("server").size(14.0)),
                    )
                }));
                entries
            })
            .min_width(220.0)
            .into_any_element(),
        )
    }

    /// A floating tab on a machine: its home is asked first, where its
    /// DCC opens a shell outside tasks.
    fn add_machine_tab(&mut self, machine: String, _: &mut Window, cx: &mut Context<Self>) {
        let Some(api) = self.api.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let asked = machine.clone();
            let card = cx
                .background_executor()
                .spawn(async move { api.machine_card(&asked) })
                .await;
            let _ = this.update(cx, |dock, cx| {
                let home = card
                    .ok()
                    .map(|card| card.home)
                    .filter(|home| !home.is_empty());
                let Some(home) = home else {
                    Toaster::error(cx.t("machinePlace.machineSilentOld"), cx);
                    return;
                };
                let Some(scope) = dock.scope() else {
                    return;
                };
                if let Some(tab) = dock.tabs.add_on_machine(&scope.key, &machine, &home) {
                    dock.session_for(&scope.key, &tab, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
