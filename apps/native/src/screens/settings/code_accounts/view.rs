//! The section as the mockup's screen 1 draws it: a card per host, its
//! accounts, and what stands between the place and the host.

use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::super::Settings;
use super::Place;
use crate::data::code_accounts::{CodeAccount, HostCard, LoginState, Reaches};
use crate::data::forge_cli::Forge;
use crate::screens::code_accounts::parts::{
    forge_icon, mark, quiet, said, status, two_lines, warning,
};
use crate::screens::code_accounts::{Ask, Where};
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::menu::{Menu, MenuAlign, MenuEntry, MenuItem};
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, spinner};

pub(super) fn count(number: usize, one: &str, many: &str) -> String {
    match number {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

fn used(account: &CodeAccount) -> String {
    match account.projects {
        0 => "Nenhum projeto usa ainda".into(),
        n => format!("Usada em {}", count(n, "projeto", "projetos")),
    }
}

/// The quiet line under the host.
fn about(card: &HostCard) -> String {
    match (card.provider, card.accounts.len()) {
        (_, 0) => match card.projects {
            1 => "1 projeto deste Mac usa este servidor".into(),
            n => format!("{n} projetos deste Mac usam este servidor"),
        },
        (Forge::Github, n) => count(n, "conta", "contas"),
        (Forge::Gitlab, _) => "Uma conta por endereço no GitLab".into(),
    }
}

fn chip(state: LoginState, cx: &Context<Settings>) -> AnyElement {
    let (text, tone) = match state {
        LoginState::Connected => ("Conectada", StateTone::Done),
        LoginState::Expired => ("Login venceu", StateTone::NeedsYou),
        LoginState::Unreachable => ("Sem resposta", StateTone::Quiet),
    };
    tag(text, tone, cx)
}

/// `.chip`
pub(super) fn tag(text: &'static str, tone: StateTone, cx: &gpui::App) -> AnyElement {
    let color = tone.text(cx.theme());
    div()
        .flex_none()
        .flex()
        .items_center()
        .h(px(20.0))
        .px(px(7.0))
        .rounded(px(10.0))
        .bg(color.opacity(0.14))
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color)
        .child(text)
        .into_any_element()
}

fn small(id: String, strong: bool) -> Button {
    Button::new(SharedString::from(id))
        .variant(if strong {
            ButtonVariant::Default
        } else {
            ButtonVariant::Outline
        })
        .size(ButtonSize::Xs)
        .text_size(11.5)
}

impl Settings {
    /// The place and "Adicionar conta", beside the section's title.
    pub(in crate::screens::settings) fn code_accounts_actions(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let place = self.code_accounts.chosen.clone();
        let places = self.place_segments(
            "code-accounts-place",
            place.clone(),
            std::rc::Rc::new(|settings, id, cx| settings.set_code_accounts_place(id, cx)),
            cx,
        );
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.0))
            .when(places.len() > 1, |row| {
                row.child(
                    div()
                        .debug_selector(|| "code-accounts-place".into())
                        .flex()
                        .items_center()
                        .gap(px(2.0))
                        .p(px(3.0))
                        .rounded(px(10.0))
                        .bg(colors.muted)
                        .children(places),
                )
            })
            .child(
                Button::new("code-accounts-add")
                    .size(ButtonSize::Sm)
                    .text_size(12.5)
                    .on_click(cx.listener(move |settings, _, window, cx| {
                        let ask = Ask::Any(settings.hosts_in_use());
                        settings.sign_in_to_code(place.clone(), ask, window, cx)
                    }))
                    .child(plus("Adicionar conta")),
            )
            .into_any_element()
    }

    pub(in crate::screens::settings) fn code_accounts_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let place = self.code_accounts.chosen.clone();
        let at = self.code_place(&place);
        let column = div()
            .debug_selector(|| "code-accounts".into())
            .flex()
            .flex_col()
            .gap(px(14.0));
        let read = self.code_accounts.read.get(&place);
        let cards = self.code_cards(&place);
        if let Some(error) = read.and_then(|read| read.error.clone()) {
            let again = place.clone();
            let whose = match &at {
                Where::Machine(name) => format!("da {name}"),
                Where::ThisMac => "deste Mac".into(),
            };
            return column
                .child(
                    warning(
                        "wifi-off",
                        said(format!("Não deu para ler as contas {whose}."), error),
                        cx,
                    )
                    .debug_selector(|| "code-accounts-error".into())
                    .child(
                        small("code-accounts-again".into(), false)
                            .on_click(cx.listener(move |settings, _, _, cx| {
                                settings.load_code_accounts(again.clone(), cx)
                            }))
                            .child("Tentar de novo"),
                    ),
                )
                .into_any_element();
        }
        let Some(cards) = cards else {
            let text = match &at {
                Where::Machine(name) if !self.code_place_answers(&place) => {
                    format!("Esperando a {name} responder")
                }
                Where::Machine(name) => format!("Lendo as contas da {name}"),
                Where::ThisMac => "Lendo as contas deste Mac".into(),
            };
            let wait = spinner("code-accounts-reading", 13.0).into_any_element();
            return column.child(status(wait, text, cx)).into_any_element();
        };
        if cards.is_empty() {
            return column
                .child(quiet(
                    "Nenhuma conta ainda. Adicione a do GitHub ou do GitLab para clonar, enviar e abrir PR.",
                    cx,
                ))
                .into_any_element();
        }
        column
            .children(
                cards
                    .iter()
                    .map(|card| self.host_card(&place, &at, card, cx))
                    .collect::<Vec<_>>(),
            )
            .into_any_element()
    }

    /// `.sec`
    fn host_card(
        &self,
        place: &Place,
        at: &Where,
        card: &HostCard,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let button = self.host_button(place, card, cx);
        let empty = card.accounts.is_empty() && !card.unreachable();
        let selector = format!("code-host-{}", card.host);
        div()
            .debug_selector(move || selector.clone())
            .rounded(px(12.0))
            .border_1()
            .border_color(colors.border)
            .bg(colors.card)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .min_w_0()
                    .px(px(14.0))
                    .py(px(11.0))
                    .when(!empty, |head| head.border_b_1().border_color(colors.border))
                    .child(mark(forge_icon(card.provider), cx))
                    .child(two_lines(card.host.clone(), about(card), cx))
                    .children(button.map(|button| div().flex_none().child(button))),
            )
            .children(
                card.accounts
                    .iter()
                    .enumerate()
                    .map(|(index, account)| self.code_account_row(place, index, account, cx))
                    .collect::<Vec<_>>(),
            )
            .children(self.out_of_reach(at, card, cx))
            .into_any_element()
    }

    fn host_button(
        &self,
        place: &Place,
        card: &HostCard,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let id = |action: &str| format!("code-host-{action}-{}", card.host);
        let ask = Ask::Host(card.provider, card.host.clone());
        let place = place.clone();
        if card.unreachable() {
            let button = small(id("again"), false)
                .on_click(cx.listener(move |settings, _, _, cx| {
                    settings.load_code_accounts(place.clone(), cx)
                }))
                .child("Tentar de novo");
            return Some(button.into_any_element());
        }
        // Nothing to click before it says whether it reaches the host.
        if card.accounts.is_empty() && card.reaches == Reaches::Asking {
            let selector = id("asking");
            let wait = spinner(SharedString::from(selector.clone()), 12.0).into_any_element();
            return Some(
                status(wait, "Conferindo".to_string(), cx)
                    .debug_selector(move || selector.clone())
                    .into_any_element(),
            );
        }
        if let (true, Some(machine)) = (card.accounts.is_empty() && card.to_carry > 0, &place) {
            let machine = machine.clone();
            let button =
                small(id("carry"), true)
                    .on_click(cx.listener(move |settings, _, _, cx| {
                        settings.carry_code_accounts(&machine, cx)
                    }))
                    .child("Levar deste Mac");
            return Some(button.into_any_element());
        }
        let sign_in = cx.listener(
            move |settings: &mut Settings, _: &gpui::ClickEvent, window, cx| {
                settings.sign_in_to_code(place.clone(), ask.clone(), window, cx)
            },
        );
        if card.accounts.is_empty() {
            return Some(
                small(id("enter"), false)
                    .on_click(sign_in)
                    .child("Entrar")
                    .into_any_element(),
            );
        }
        (card.provider == Forge::Github).then(|| {
            small(id("other"), false)
                .on_click(sign_in)
                .child(plus("Outra conta"))
                .into_any_element()
        })
    }

    /// `.ac`
    fn code_account_row(
        &self,
        place: &Place,
        index: usize,
        account: &CodeAccount,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let key = format!("{}-{}", account.host, account.login);
        let again = (account.state == LoginState::Expired).then(|| {
            let place = place.clone();
            let ask = Ask::Host(account.provider, account.host.clone());
            small(format!("code-account-again-{key}"), false)
                .on_click(cx.listener(move |settings, _, window, cx| {
                    settings.sign_in_to_code(place.clone(), ask.clone(), window, cx)
                }))
                .child("Entrar de novo")
        });
        let menu = {
            let this = cx.entity().downgrade();
            let (place, account) = (place.clone(), account.clone());
            let (hover, muted) = (colors.muted, colors.muted_foreground);
            let selector = format!("code-account-more-{key}");
            Menu::dropdown(
                SharedString::from(selector.clone()),
                move |open| {
                    div()
                        .debug_selector(move || selector.clone())
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(24.0))
                        .rounded(px(7.0))
                        .cursor_pointer()
                        .when(open, |button| button.bg(hover))
                        .hover(move |button| button.bg(hover))
                        .child(Icon::new("ellipsis").size(14.0).color(muted))
                        .into_any_element()
                },
                move |_, _| {
                    let (this, place, account) = (this.clone(), place.clone(), account.clone());
                    vec![MenuEntry::from(MenuItem::new("Sair", move |_, cx| {
                        let _ = this.update(cx, |settings, cx| {
                            settings.ask_sign_out(place.clone(), account.clone(), cx)
                        });
                    }))]
                },
            )
            .align(MenuAlign::End)
            .min_width(120.0)
        };
        div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .min_w_0()
            .px(px(14.0))
            .py(px(9.0))
            .when(index > 0, |row| {
                row.border_t_1().border_color(colors.border)
            })
            .child(
                div()
                    .flex_none()
                    .size(px(24.0))
                    .rounded_full()
                    .bg(colors.muted)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(crate::data::avatar::initials(&account.name())),
            )
            .child(two_lines(account.name(), used(account), cx))
            .child(chip(account.state, cx))
            .children(again.map(|again| div().flex_none().child(again)))
            // An old login with no name cannot be left by name.
            .when(!account.login.is_empty(), |row| {
                row.child(div().flex_none().child(menu))
            })
            .into_any_element()
    }

    fn out_of_reach(
        &self,
        at: &Where,
        card: &HostCard,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let Reaches::No { mac } = card.reaches else {
            return None;
        };
        let rest = match at {
            Where::Machine(name) => {
                let here = if mac { "Neste Mac ele abre. " } else { "" };
                format!(
                    "{here}Pode ser VPN, túnel ou bloqueio de rede. Entrar só funciona depois que a {name} alcançar o endereço."
                )
            }
            Where::ThisMac => {
                "Pode ser VPN, túnel ou bloqueio de rede. Entrar só funciona depois que o endereço abrir aqui.".into()
            }
        };
        Some(
            div()
                .px(px(14.0))
                .py(px(12.0))
                .child(
                    warning(
                        "wifi-off",
                        said(format!("{} não alcança este servidor.", at.itself()), rest),
                        cx,
                    )
                    .debug_selector(|| "code-host-unreachable".into()),
                )
                .into_any_element(),
        )
    }
}

fn plus(text: &'static str) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(Icon::new("plus").size(13.0))
        .child(text)
}
