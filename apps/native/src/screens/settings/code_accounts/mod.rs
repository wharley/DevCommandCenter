//! "Contas de código" (`docs/mockups/contas-de-codigo.html`, local): the
//! GitHub and GitLab accounts of this Mac or of a machine, one card per
//! host. A project uses the account that has access to it, so nothing is
//! chosen here: accounts come in, are taken from this Mac, and leave. "Preparar
//! a máquina" counts the same hosts.

mod carry;
#[cfg(test)]
mod pictures;
mod sign_out;
mod view;

use std::collections::HashMap;

use gpui::{AnyElement, AppContext, Context, Entity, IntoElement, Subscription, Window};

use super::Settings;
use super::connections::Reach;
use crate::data::code_accounts::{
    Accounts, CodeHost, HostCard, Reaches, cards, check_all, to_check,
};
use crate::data::desktop_api::DesktopApi;
use crate::screens::code_accounts::{Ask, CodeSignIn, CodeSignInEvent, Where, words};
use crate::ui::Toaster;
use carry::{CarryEvent, CarrySheet};
use sign_out::SignOut;

/// What a place answered last.
#[derive(Default)]
struct Read {
    accounts: Option<Accounts>,
    checks: HashMap<String, Reaches>,
    error: Option<String>,
    reading: bool,
    /// Asked again while it was being read.
    again: bool,
}

enum Open {
    SignIn {
        sheet: Entity<CodeSignIn>,
        _events: Subscription,
    },
    Carry {
        sheet: Entity<CarrySheet>,
        _events: Subscription,
    },
    SignOut(SignOut),
}

/// A place: `None` is this Mac.
type Place = Option<String>;

#[derive(Default)]
pub(super) struct CodeAccounts {
    chosen: Place,
    read: HashMap<Place, Read>,
    open: Option<Open>,
}

impl CodeAccounts {
    /// As if Settings just opened (a desktop set by a test).
    #[cfg(test)]
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    fn mac(&self) -> Option<&Accounts> {
        self.read.get(&None)?.accounts.as_ref()
    }
}

impl Settings {
    /// The section opens: this Mac's accounts and the machines there are.
    pub(super) fn ensure_code_accounts(&mut self, cx: &mut Context<Self>) {
        if self.connections.machines.list.is_empty() {
            self.load_machines(cx);
        }
        if !self
            .code_accounts
            .read
            .contains_key(&self.code_accounts.chosen)
        {
            self.load_code_accounts(self.code_accounts.chosen.clone(), cx);
        }
    }

    /// "Este Mac", or a machine.
    pub fn set_code_accounts_place(&mut self, place: Option<String>, cx: &mut Context<Self>) {
        self.code_accounts.chosen = place;
        self.ensure_code_accounts(cx);
        cx.notify();
    }

    fn code_place(&self, place: &Place) -> Where {
        match place {
            None => Where::ThisMac,
            Some(id) => Where::Machine(self.machine_display_name(id)),
        }
    }

    fn code_api(&self, place: &Place) -> Option<DesktopApi> {
        let api = self.general.api()?;
        Some(match place {
            None => api,
            Some(id) => api.on_machine(id),
        })
    }

    /// Reads the accounts of a place, then which of the hosts without one it
    /// reaches. A machine's cards need this Mac's own, read once.
    pub(super) fn load_code_accounts(&mut self, place: Place, cx: &mut Context<Self>) {
        let (Some(api), Some(here)) = (self.code_api(&place), self.general.api()) else {
            return;
        };
        let known_mac = self.code_accounts.mac().cloned();
        let read = self.code_accounts.read.entry(place.clone()).or_default();
        if read.reading {
            read.again = true;
            return;
        }
        read.reading = true;
        read.error = None;
        cx.notify();
        let of_machine = place.is_some();
        cx.spawn(async move |this, cx| {
            let answer = cx
                .background_executor()
                .spawn({
                    let (api, here) = (api.clone(), here.clone());
                    async move {
                        if !of_machine {
                            return (None, api.code_accounts());
                        }
                        let mac = known_mac.or_else(|| here.code_accounts().ok());
                        (mac, api.code_accounts())
                    }
                })
                .await;
            let (mac, own) = answer;
            let own = match own {
                Ok(own) => own,
                Err(error) => {
                    let _ = this.update(cx, |settings, cx| {
                        let text = words(&error, cx);
                        settings.keep_mac_accounts(mac, cx);
                        settings.code_accounts_ended(&place, Some(text), cx);
                    });
                    return;
                }
            };
            let hosts = match &mac {
                Some(mac) => to_check(mac, Some(&own)),
                None => to_check(&own, None),
            };
            let shown = this.update(cx, |settings, cx| {
                settings.keep_mac_accounts(mac, cx);
                let read = settings
                    .code_accounts
                    .read
                    .entry(place.clone())
                    .or_default();
                read.accounts = Some(own);
                cx.notify();
            });
            if shown.is_err() {
                return;
            }
            let checks = cx
                .background_executor()
                .spawn(async move { check_all(&api, of_machine.then_some(&here), &hosts) })
                .await;
            let _ = this.update(cx, |settings, cx| {
                let read = settings
                    .code_accounts
                    .read
                    .entry(place.clone())
                    .or_default();
                read.checks = checks;
                settings.code_accounts_ended(&place, None, cx);
            });
        })
        .detach();
    }

    /// Read along with a machine's, when nobody had looked at them yet.
    fn keep_mac_accounts(&mut self, mac: Option<Accounts>, cx: &mut Context<Self>) {
        if let Some(mac) = mac
            && self.code_accounts.mac().is_none()
        {
            self.code_accounts.read.entry(None).or_default().accounts = Some(mac);
            cx.notify();
        }
    }

    fn code_accounts_ended(
        &mut self,
        place: &Place,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let read = self.code_accounts.read.entry(place.clone()).or_default();
        read.reading = false;
        read.error = error;
        if std::mem::take(&mut read.again) {
            self.load_code_accounts(place.clone(), cx);
        }
        cx.notify();
    }

    /// The hosts of a place, once its accounts are read.
    pub(super) fn code_cards(&self, place: &Option<String>) -> Option<Vec<HostCard>> {
        let read = self.code_accounts.read.get(place)?;
        let own = read.accounts.as_ref()?;
        Some(match place {
            None => cards(own, None, &read.checks),
            Some(_) => cards(
                self.code_accounts.mac().unwrap_or(&Accounts::default()),
                Some(own),
                &read.checks,
            ),
        })
    }

    /// The hosts this Mac's projects use.
    fn hosts_in_use(&self) -> Vec<CodeHost> {
        self.code_accounts
            .mac()
            .map(|mac| mac.hosts.clone())
            .unwrap_or_default()
    }

    /// As before a place said which hosts it reaches.
    #[cfg(test)]
    pub(super) fn asking_for_test(&mut self, place: Option<String>, cx: &mut Context<Self>) {
        if let Some(read) = self.code_accounts.read.get_mut(&place) {
            read.checks.clear();
        }
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn token_page_for_test(&self, cx: &gpui::App) -> Option<String> {
        match &self.code_accounts.open {
            Some(Open::SignIn { sheet, .. }) => sheet.read(cx).token_page(),
            _ => None,
        }
    }

    /// Signing in, wherever it was asked from.
    pub(super) fn sign_in_to_code(
        &mut self,
        place: Option<String>,
        ask: Ask,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(api) = self.code_api(&place) else {
            return;
        };
        let at = self.code_place(&place);
        let sheet = cx.new(|cx| CodeSignIn::new(api, at.clone(), ask, window, cx));
        let events = cx.subscribe(&sheet, move |settings, _, event, cx| {
            settings.code_accounts.open = None;
            if let CodeSignInEvent::SignedIn(host) = event {
                let text = match &at {
                    Where::ThisMac => format!("Conta de {host} conectada neste Mac"),
                    Where::Machine(name) => format!("Conta de {host} conectada na {name}"),
                };
                Toaster::success(text, cx);
                settings.load_code_accounts(place.clone(), cx);
            }
            cx.notify();
        });
        self.code_accounts.open = Some(Open::SignIn {
            sheet,
            _events: events,
        });
        cx.notify();
    }

    /// "Levar deste Mac".
    pub(super) fn carry_code_accounts(&mut self, machine_id: &str, cx: &mut Context<Self>) {
        let Some(api) = self.general.api() else {
            return;
        };
        let machine = self.machine_display_name(machine_id);
        let there = self
            .code_accounts
            .read
            .get(&Some(machine_id.to_string()))
            .and_then(|read| read.accounts.clone())
            .unwrap_or_default();
        let id = machine_id.to_string();
        let sheet = cx.new(|cx| CarrySheet::new(api, id.clone(), machine, there.accounts, cx));
        let events = cx.subscribe(&sheet, move |settings, _, event, cx| {
            let CarryEvent::Closed { sent } = event;
            settings.code_accounts.open = None;
            if *sent {
                settings.load_code_accounts(Some(id.clone()), cx);
            }
            cx.notify();
        });
        self.code_accounts.open = Some(Open::Carry {
            sheet,
            _events: events,
        });
        cx.notify();
    }

    /// The sheet over the screen, if one is open.
    pub(super) fn code_accounts_dialog(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        match self.code_accounts.open.as_ref()? {
            Open::SignIn { sheet, .. } => Some(sheet.clone().into_any_element()),
            Open::Carry { sheet, .. } => Some(sheet.clone().into_any_element()),
            Open::SignOut(_) => self.sign_out_dialog(cx),
        }
    }

    fn code_place_answers(&self, place: &Place) -> bool {
        match place {
            None => true,
            Some(id) => matches!(
                self.connections.machines.reach.get(id),
                Some(Reach::Online(_))
            ),
        }
    }
}
