//! "Sair de <conta>?" (the mockup's screen 4): which projects lose it, and
//! that nothing is erased at the forge.

use gpui::{AnyElement, Context, div, prelude::*, px};

use super::super::Settings;
use super::{Open, Place};
use crate::data::code_accounts::CodeAccount;
use crate::screens::code_accounts::parts::{Sheet, action, failure, quiet};
use crate::screens::code_accounts::{Where, words};

pub(super) struct SignOut {
    place: Place,
    account: CodeAccount,
    leaving: bool,
    error: Option<String>,
}

fn who_loses(projects: usize, at: &Where) -> String {
    let there = match at {
        Where::ThisMac => "aqui",
        Where::Machine(_) => "lá",
    };
    match projects {
        0 => format!("Nenhum projeto usa esta conta {there}."),
        1 => format!(
            "1 projeto usa esta conta {there}. Ele fica sem conta até você entrar de novo ou outra conta ter acesso."
        ),
        n => format!(
            "{n} projetos usam esta conta {there}. Eles ficam sem conta até você entrar de novo ou outra conta ter acesso."
        ),
    }
}

impl Settings {
    pub(in crate::screens::settings) fn ask_sign_out(
        &mut self,
        place: Option<String>,
        account: CodeAccount,
        cx: &mut Context<Self>,
    ) {
        self.code_accounts.open = Some(Open::SignOut(SignOut {
            place,
            account,
            leaving: false,
            error: None,
        }));
        cx.notify();
    }

    fn close_sign_out(&mut self, cx: &mut Context<Self>) {
        // While it leaves, the answer closes it.
        if matches!(&self.code_accounts.open, Some(Open::SignOut(ask)) if !ask.leaving) {
            self.code_accounts.open = None;
            cx.notify();
        }
    }

    fn sign_out_of_code(&mut self, cx: &mut Context<Self>) {
        let Some(Open::SignOut(ask)) = self.code_accounts.open.as_mut() else {
            return;
        };
        if ask.leaving {
            return;
        }
        ask.leaving = true;
        ask.error = None;
        let (place, account) = (ask.place.clone(), ask.account.clone());
        cx.notify();
        let Some(api) = self.code_api(&place) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let left = cx
                .background_executor()
                .spawn(async move { api.leave_code_account(&account) })
                .await;
            let _ = this.update(cx, |settings, cx| {
                match left {
                    Ok(()) => {
                        settings.code_accounts.open = None;
                        settings.load_code_accounts(place, cx);
                    }
                    Err(error) => {
                        let text = words(&error, cx);
                        if let Some(Open::SignOut(ask)) = settings.code_accounts.open.as_mut() {
                            ask.leaving = false;
                            ask.error = Some(text);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn sign_out_dialog(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Some(Open::SignOut(ask)) = self.code_accounts.open.as_ref() else {
            return None;
        };
        let at = self.code_place(&ask.place);
        let site = ask.account.provider.label();
        let nothing = match &at {
            Where::ThisMac => format!("Nada é apagado no {site}."),
            Where::Machine(_) => format!("Nada é apagado no {site} nem neste Mac."),
        };
        let mut body = vec![
            div()
                .text_size(px(12.5))
                .line_height(px(19.0))
                .child(who_loses(ask.account.projects, &at))
                .into_any_element(),
            quiet(nothing, cx),
        ];
        body.extend(ask.error.clone().map(|error| failure(error, cx)));
        let sheet = Sheet {
            id: "code-account-leave",
            title: format!("Sair de {}?", ask.account.name()),
            subtitle: format!("{}, em {}.", at.at(), ask.account.host),
            body,
            footer: vec![
                action("code-account-leave-cancel", false)
                    .disabled(ask.leaving)
                    .on_click(cx.listener(|settings, _, _, cx| settings.close_sign_out(cx)))
                    .child("Cancelar")
                    .into_any_element(),
                action("code-account-leave-ok", false)
                    .disabled(ask.leaving)
                    .on_click(cx.listener(|settings, _, _, cx| settings.sign_out_of_code(cx)))
                    .child(if ask.leaving {
                        "Saindo"
                    } else {
                        "Sair da conta"
                    })
                    .into_any_element(),
            ],
            focus: None,
        };
        let this = cx.entity().downgrade();
        Some(
            sheet
                .build(
                    move |_, cx| {
                        let _ = this.update(cx, |settings, cx| settings.close_sign_out(cx));
                    },
                    cx,
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_how_many_projects_lose_the_account() {
        let vps = Where::Machine("VPS Exemplo".into());
        assert_eq!(
            who_loses(1, &vps),
            "1 projeto usa esta conta lá. Ele fica sem conta até você entrar de novo ou outra conta ter acesso."
        );
        assert!(who_loses(3, &Where::ThisMac).starts_with("3 projetos usam esta conta aqui. Eles"));
        assert_eq!(who_loses(0, &vps), "Nenhum projeto usa esta conta lá.");
    }
}
