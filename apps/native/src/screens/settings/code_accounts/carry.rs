//! "Levar contas para a VPS" (the mockup's screen 6): the accounts of this
//! Mac the person marks go to the machine, which tries each one. One that
//! cannot go says why, and one whose host the machine does not reach right
//! now is shown without being offered.

use std::collections::{HashMap, HashSet};

use gpui::{AnyElement, Context, EventEmitter, Render, SharedString, Window, div, prelude::*, px};

use super::view::{count, tag};
use crate::data::code_accounts::{Carried, CodeAccount, LoginState, Stays};
use crate::data::desktop_api::DesktopApi;
use crate::data::forge_cli::Forge;
use crate::screens::code_accounts::parts::{
    Sheet, action, failure, forge_icon, mark, option, quiet, status, two_lines,
};
use crate::screens::code_accounts::words;
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, spinner};

pub(super) enum CarryEvent {
    /// `sent`: something was tried on the machine.
    Closed { sent: bool },
}

type Key = (Forge, String, String);

fn key(account: &CodeAccount) -> Key {
    (
        account.provider,
        account.host.clone(),
        account.login.clone(),
    )
}

pub(super) struct CarrySheet {
    api: DesktopApi,
    machine_id: String,
    machine: String,
    /// The accounts the machine has: these do not go again.
    there: Vec<CodeAccount>,
    /// `None` while this Mac's are read.
    list: Option<Vec<CodeAccount>>,
    /// Whether the machine reaches each host, asked each time this opens;
    /// none yet while it is asked.
    reaches: HashMap<String, bool>,
    /// The ones the person took off.
    off: HashSet<Key>,
    /// What each one is doing on its way.
    sending: HashSet<Key>,
    results: Vec<Carried>,
    error: Option<String>,
}

impl EventEmitter<CarryEvent> for CarrySheet {}

impl CarrySheet {
    pub(super) fn new(
        api: DesktopApi,
        machine_id: String,
        machine: String,
        there: Vec<CodeAccount>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut sheet = Self {
            api,
            machine_id,
            machine,
            there,
            list: None,
            reaches: HashMap::new(),
            off: HashSet::new(),
            sending: HashSet::new(),
            results: Vec::new(),
            error: None,
        };
        sheet.read(cx);
        sheet
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        let (api, id) = (self.api.clone(), self.machine_id.clone());
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { api.accounts_to_carry(&id) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match read {
                    Ok(mut list) => {
                        list.retain(|account| {
                            !this.there.iter().any(|there| {
                                key(there) == key(account) && there.state == LoginState::Connected
                            })
                        });
                        // The ones that stay come last.
                        list.sort_by_key(|account| account.stays.is_some());
                        this.ask_reach(&list, cx);
                        this.list = Some(list);
                    }
                    Err(error) => this.error = Some(words(&error, cx)),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Each host apart: one that takes long does not hold the others.
    fn ask_reach(&mut self, list: &[CodeAccount], cx: &mut Context<Self>) {
        self.reaches.clear();
        let hosts: HashSet<String> = list
            .iter()
            .filter(|account| account.stays.is_none())
            .map(|account| account.host.clone())
            .collect();
        for host in hosts {
            let machine = self.api.on_machine(&self.machine_id);
            cx.spawn(async move |this, cx| {
                let asked = host.clone();
                let check = cx
                    .background_executor()
                    .spawn(async move { machine.check_code_host(&asked) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    // Not told: the machine says it when the account arrives.
                    let reaches = check.map_or(true, |check| check.reaches);
                    this.reaches.insert(host, reaches);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    #[cfg(test)]
    pub(super) fn refused_for_test(&mut self, host: &str) {
        self.reaches.insert(host.into(), false);
    }

    /// It can go: nothing keeps it here and the machine reaches its host.
    fn goes(&self, account: &CodeAccount) -> bool {
        account.stays.is_none() && self.reaches.get(&account.host) == Some(&true)
    }

    fn chosen(&self) -> Vec<CodeAccount> {
        self.list
            .iter()
            .flatten()
            .filter(|account| self.goes(account) && !self.off.contains(&key(account)))
            .cloned()
            .collect()
    }

    fn toggle(&mut self, account: Key, cx: &mut Context<Self>) {
        if !self.sending.is_empty() {
            return;
        }
        if !self.off.remove(&account) {
            self.off.insert(account);
        }
        cx.notify();
    }

    pub(super) fn send_chosen(&mut self, cx: &mut Context<Self>) {
        self.send(self.chosen(), cx);
    }

    fn send(&mut self, accounts: Vec<CodeAccount>, cx: &mut Context<Self>) {
        if accounts.is_empty() || !self.sending.is_empty() {
            return;
        }
        self.error = None;
        self.sending = accounts.iter().map(key).collect();
        let (api, id) = (self.api.clone(), self.machine_id.clone());
        cx.spawn(async move |this, cx| {
            let sent = cx
                .background_executor()
                .spawn(async move { api.carry_accounts(&id, &accounts) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.sending.clear();
                match sent {
                    // "Tentar de novo" sends one: the others keep theirs.
                    Ok(answers) => {
                        for answer in answers {
                            let same = |kept: &Carried| {
                                (kept.provider, &kept.host, &kept.login)
                                    == (answer.provider, &answer.host, &answer.login)
                            };
                            match this.results.iter_mut().find(|kept| same(kept)) {
                                Some(kept) => *kept = answer,
                                None => this.results.push(answer),
                            }
                        }
                    }
                    Err(error) => this.error = Some(words(&error, cx)),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        cx.emit(CarryEvent::Closed {
            sent: !self.results.is_empty() || !self.sending.is_empty(),
        });
    }

    fn choose_row(
        &self,
        index: usize,
        account: &CodeAccount,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = key(account);
        let goes = self.goes(account);
        let on = goes && !self.off.contains(&id);
        let asking = account.stays.is_none() && !self.reaches.contains_key(&account.host);
        let refused = account.stays.is_none() && !goes && !asking;
        let detail = match account.stays {
            None => account.host.clone(),
            Some(Stays::Renews) => {
                format!("{}, entre por código na {}", account.host, self.machine)
            }
            Some(Stays::Expired) => {
                format!("{}, o login venceu neste Mac", account.host)
            }
        };
        let hover = cx.theme().colors.muted.opacity(0.4);
        let row = option(on, cx)
            .child(mark(forge_icon(account.provider), cx))
            .child(two_lines(account.name(), detail, cx))
            .when(on, |row| row.child(Icon::new("check").size(14.0)))
            .when(asking, |row| {
                row.child(spinner(("code-carry-asking", index), 12.0))
            })
            .when(refused, |row| {
                row.child(tag("Não conectou", StateTone::NeedsYou, cx))
            });
        if !goes {
            return row
                .debug_selector(move || format!("code-carry-stays-{index}"))
                .when(account.stays.is_some(), |row| row.opacity(0.6))
                .into_any_element();
        }
        row.id(("code-carry", index))
            .debug_selector(move || format!("code-carry-{index}"))
            .cursor_pointer()
            .hover(move |row| row.bg(hover))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(id.clone(), cx)))
            .into_any_element()
    }

    fn choose_sheet(&self, cx: &mut Context<Self>) -> Sheet {
        let mut body: Vec<AnyElement> = Vec::new();
        match &self.list {
            None if self.error.is_none() => body.push(
                status(
                    spinner("code-carry-reading", 12.0).into_any_element(),
                    "Lendo as contas deste Mac",
                    cx,
                )
                .into_any_element(),
            ),
            None => {}
            Some(list) if list.is_empty() => {
                body.push(quiet("Nenhuma conta deste Mac falta lá.", cx))
            }
            Some(list) => {
                body.extend(
                    list.iter()
                        .enumerate()
                        .map(|(index, account)| self.choose_row(index, account, cx)),
                );
                let mut refused: Vec<&str> = self
                    .reaches
                    .iter()
                    .filter(|(_, reaches)| !**reaches)
                    .map(|(host, _)| host.as_str())
                    .collect();
                refused.sort_unstable();
                if !refused.is_empty() {
                    body.push(quiet(
                        format!(
                            "A {} não conectou em {}. Pode ser VPN, túnel ou bloqueio de rede. A conta continua neste Mac.",
                            self.machine,
                            refused.join(", ")
                        ),
                        cx,
                    ));
                }
                if let Some(account) = list
                    .iter()
                    .find(|account| account.stays == Some(Stays::Renews))
                {
                    body.push(quiet(
                        format!(
                            "O login do {} se renova sozinho: usar o mesmo nos dois lugares derrubaria um deles.",
                            account.host
                        ),
                        cx,
                    ));
                }
            }
        }
        body.extend(self.error.clone().map(|error| failure(error, cx)));
        let chosen = self.chosen();
        let busy = !self.sending.is_empty();
        let go = if self.list.is_none() && self.error.is_some() {
            action("code-carry-read-again", true)
                .on_click(cx.listener(|this, _, _, cx| this.read(cx)))
                .child("Tentar de novo")
        } else {
            action("code-carry-send", true)
                .disabled(chosen.is_empty() || busy)
                .child(if busy {
                    "Levando".to_string()
                } else if chosen.is_empty() {
                    "Levar contas".to_string()
                } else {
                    format!("Levar {}", count(chosen.len(), "conta", "contas"))
                })
                .on_click(cx.listener(|this, _, _, cx| this.send_chosen(cx)))
        };
        Sheet {
            id: "code-carry-sheet",
            title: format!("Levar contas para a {}", self.machine),
            subtitle: format!("A {} vai agir nesses projetos como você.", self.machine),
            body,
            footer: vec![
                action("code-carry-cancel", false)
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
                    .child("Cancelar")
                    .into_any_element(),
                go.into_any_element(),
            ],
            focus: None,
        }
    }

    fn result_row(&self, index: usize, result: &Carried, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (done, todo) = (StateTone::Done.text(theme), StateTone::NeedsYou.text(theme));
        let account = self
            .list
            .iter()
            .flatten()
            .find(|account| {
                key(account) == (result.provider, result.host.clone(), result.login.clone())
            })
            .cloned();
        let sending = account
            .as_ref()
            .is_some_and(|account| self.sending.contains(&key(account)));
        let badge = div()
            .flex_none()
            .size(px(18.0))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center();
        let badge = match (&result.error, sending) {
            (_, true) => badge.child(spinner(("code-carry-spin", index), 12.0)),
            (None, _) => badge
                .bg(done.opacity(0.16))
                .child(Icon::new("check").size(11.0).stroke(2.4).color(done)),
            (Some(_), _) => badge.border_1().border_dashed().border_color(todo),
        };
        // Why it did not go is read whole, however long.
        let texts = div()
            .flex_1()
            .min_w_0()
            .child(two_lines(result.login.clone(), result.host.clone(), cx))
            .children(result.error.clone().map(|why| quiet(why, cx)));
        let again = result.error.is_some().then_some(account).flatten();
        div()
            .debug_selector(move || format!("code-carry-result-{index}"))
            .flex()
            .items_center()
            .gap(px(10.0))
            .py(px(4.0))
            .child(badge)
            .child(texts)
            .children(again.map(|account| {
                div().flex_none().child(
                    Button::new(SharedString::from(format!("code-carry-again-{index}")))
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Xs)
                        .text_size(11.5)
                        .disabled(!self.sending.is_empty())
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.send(vec![account.clone()], cx)),
                        )
                        .child("Tentar de novo"),
                )
            }))
            .into_any_element()
    }

    fn result_sheet(&self, cx: &mut Context<Self>) -> Sheet {
        let mut body: Vec<AnyElement> = self
            .results
            .iter()
            .enumerate()
            .map(|(index, result)| self.result_row(index, result, cx))
            .collect();
        body.extend(self.error.clone().map(|error| failure(error, cx)));
        body.push(quiet(
            "Para tirar o acesso, use \u{201c}Sair\u{201d} na conta. Revogar no site do GitHub ou do GitLab tira dos dois lugares.",
            cx,
        ));
        Sheet {
            id: "code-carry-done",
            title: format!("Contas na {}", self.machine),
            subtitle: format!("A {} conferiu cada uma.", self.machine),
            body,
            footer: vec![
                action("code-carry-ok", true)
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
                    .child("Pronto")
                    .into_any_element(),
            ],
            focus: None,
        }
    }
}

impl Render for CarrySheet {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sheet = if self.results.is_empty() {
            self.choose_sheet(cx)
        } else {
            self.result_sheet(cx)
        };
        let this = cx.entity().downgrade();
        sheet.build(
            move |_, cx| {
                let _ = this.update(cx, |this, cx| this.close(cx));
            },
            cx,
        )
    }
}
