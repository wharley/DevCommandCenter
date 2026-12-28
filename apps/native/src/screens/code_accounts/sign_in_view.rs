//! How "Adicionar conta", the one-time code and the pasted token read.

use gpui::{
    AnyElement, Context, Entity, Focusable, FontWeight, Render, SharedString, StyledText, Window,
    div, prelude::*, px,
};

use super::Where;
use super::parts::{
    Sheet, action, dot, failure, field, forge_icon, mark, option, quiet, status, step, two_lines,
    warning,
};
use super::sign_in::{Choice, CodeSignIn, Step, Typed};
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::text_input::TextInput;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, spinner};

impl CodeSignIn {
    fn choose_sheet(&self, cx: &mut Context<Self>) -> Sheet {
        let mut choices: Vec<(Choice, String, &'static str, String, String)> = vec![
            (
                Choice::Github,
                "github".into(),
                "github",
                "GitHub".into(),
                "github.com".into(),
            ),
            (
                Choice::Gitlab,
                "gitlab".into(),
                "gitlab",
                "GitLab".into(),
                "gitlab.com".into(),
            ),
        ];
        choices.extend(self.known.iter().enumerate().map(|(index, used)| {
            (
                Choice::Known(index),
                format!("known-{index}"),
                forge_icon(used.provider),
                used.host.clone(),
                match used.projects {
                    1 => "1 projeto deste Mac usa este servidor".into(),
                    many => format!("{many} projetos deste Mac usam este servidor"),
                },
            )
        }));
        choices.push((
            Choice::Company,
            "server".into(),
            "server",
            if self.known.is_empty() {
                "Servidor da empresa".into()
            } else {
                "Outro servidor".into()
            },
            "GitHub Enterprise ou GitLab próprio".into(),
        ));
        let mut body: Vec<AnyElement> = choices
            .into_iter()
            .map(|(choice, key, icon, name, detail)| {
                let on = self.choice == choice;
                let hover = cx.theme().colors.muted.opacity(0.4);
                option(on, cx)
                    .id(SharedString::from(format!("code-account-option-{key}")))
                    .debug_selector(move || format!("code-account-option-{key}"))
                    .cursor_pointer()
                    .hover(move |option| option.bg(hover))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.choose(choice, window, cx)),
                    )
                    .child(mark(icon, cx))
                    .child(two_lines(name, detail, cx))
                    .when(on, |option| option.child(Icon::new("check").size(14.0)))
                    .into_any_element()
            })
            .collect();
        if self.choice == Choice::Company {
            body.push(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .child("Endereço")
                    .into_any_element(),
            );
            body.push(field("code-account-address", self.address.clone(), cx).into_any_element());
            body.extend(self.address_said(cx));
        }
        Sheet {
            id: "code-account-add",
            title: "Adicionar conta".into(),
            subtitle: format!("{}.", self.place.at()),
            body,
            footer: vec![
                self.cancel(cx),
                action("code-account-continue", true)
                    .disabled(!self.can_go_on())
                    .on_click(cx.listener(|this, _, _, cx| this.go_on(cx)))
                    .child("Continuar")
                    .into_any_element(),
            ],
            focus: None,
        }
    }

    fn address_said(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (before, text) = match &self.typed {
            Typed::Nothing => return None,
            Typed::Checking => (
                spinner("code-account-checking", 12.0).into_any_element(),
                "Conferindo o endereço".to_string(),
            ),
            Typed::Failed(why) => (dot(StateTone::Failed, cx), why.clone()),
            Typed::Found(check) => match check.provider {
                _ if !check.reaches => (
                    dot(StateTone::NeedsYou, cx),
                    format!("{} não alcança este endereço", self.place.itself()),
                ),
                None => (
                    dot(StateTone::NeedsYou, cx),
                    "Este endereço não é de um GitHub nem de um GitLab".into(),
                ),
                Some(forge) => (
                    dot(StateTone::Done, cx),
                    match &self.place {
                        Where::ThisMac => format!("{} encontrado", forge.label()),
                        Where::Machine(name) => {
                            format!("{} encontrado, a {name} alcança", forge.label())
                        }
                    },
                ),
            },
        };
        Some(
            status(before, text, cx)
                .debug_selector(|| "code-account-address-said".into())
                .into_any_element(),
        )
    }

    fn cancel(&self, cx: &mut Context<Self>) -> AnyElement {
        action("code-account-cancel", false)
            .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
            .child("Cancelar")
            .into_any_element()
    }

    fn retry_footer(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        vec![
            self.cancel(cx),
            action("code-account-retry", true)
                .on_click(cx.listener(|this, _, _, cx| this.retry(cx)))
                .child("Tentar de novo")
                .into_any_element(),
        ]
    }

    fn waits(&self) -> String {
        match &self.place {
            Where::ThisMac => format!("Esperando o {} confirmar", self.forge.label()),
            Where::Machine(name) => format!("Esperando a {name} confirmar"),
        }
    }

    fn code_sheet(&self, cx: &mut Context<Self>) -> Sheet {
        let sheet = |body, footer| Sheet {
            id: "code-account-code",
            title: format!("Entrar no {}", self.host),
            subtitle: format!("{}.", self.place.at()),
            body,
            footer,
            focus: None,
        };
        if let Some(error) = &self.error {
            return sheet(vec![failure(error.clone(), cx)], self.retry_footer(cx));
        }
        let Some((url, code)) = self.prompt() else {
            let text = match (&self.step, &self.place) {
                (Step::Opening, _) => "Conferindo o endereço".to_string(),
                (_, Where::ThisMac) => "Abrindo o login".to_string(),
                (_, Where::Machine(name)) => format!("Abrindo o login na {name}"),
            };
            let wait = spinner("code-account-starting", 13.0).into_any_element();
            return sheet(
                vec![status(wait, text, cx).into_any_element()],
                vec![self.cancel(cx)],
            );
        };
        let colors = cx.theme().colors.clone();
        let label = self.forge.label();
        let open = format!("Abra o {label} ");
        let with = "com a conta que quer adicionar";
        let bold = open.len()..open.len() + with.len();
        let shown = code
            .replace('-', "\u{2011}")
            .chars()
            .map(String::from)
            .collect::<Vec<_>>()
            .join("\u{2009}");
        let body = vec![
            step("1", "Copie o código", cx).into_any_element(),
            div()
                .debug_selector(|| "code-account-code-shown".into())
                .py(px(14.0))
                .rounded(px(12.0))
                .border_1()
                .border_color(colors.border)
                .bg(colors.muted.opacity(0.35))
                .flex()
                .justify_center()
                .font_family(cx.theme().fonts.mono.clone())
                .text_size(px(26.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(shown)
                .into_any_element(),
            step(
                "2",
                StyledText::new(SharedString::from(format!("{open}{with}")))
                    .with_highlights([(bold, FontWeight::SEMIBOLD.into())]),
                cx,
            )
            .into_any_element(),
            warning(
                forge_icon(self.forge),
                "O navegador pode estar em outra conta. Confira a foto no canto da página antes de autorizar.",
                cx,
            )
            .into_any_element(),
            status(
                spinner("code-account-waiting", 12.0).into_any_element(),
                self.waits(),
                cx,
            )
            .into_any_element(),
        ];
        let footer = vec![
            action("code-account-copy", false)
                .on_click(cx.listener(|this, _, _, cx| this.copy(cx)))
                .child(with_icon(
                    if self.copied { "check" } else { "copy" },
                    if self.copied { "Copiado" } else { "Copiar" }.into(),
                ))
                .into_any_element(),
            action("code-account-open", true)
                .on_click(move |_, _, cx| cx.open_url(&url))
                .child(with_icon("external-link", format!("Abrir o {label}")))
                .into_any_element(),
        ];
        sheet(body, footer)
    }

    fn token_sheet(&self, page: Option<String>, sending: bool, cx: &mut Context<Self>) -> Sheet {
        let create = match &page {
            Some(_) => "Crie um token, com as permissões já marcadas",
            None => "Crie um token com as permissões api e write_repository",
        };
        let kept = match &self.place {
            Where::ThisMac => {
                "O token fica guardado só neste Mac, no programa do GitLab. O DCC não guarda nem mostra de novo.".to_string()
            }
            Where::Machine(name) => format!(
                "O token vai direto para a {name} e fica guardado só lá. O DCC não guarda nem mostra de novo."
            ),
        };
        let muted = cx.theme().colors.muted_foreground;
        let input: Entity<TextInput> = self.token.clone();
        let mut body = vec![
            step("1", create, cx)
                .children(page.map(|page| {
                    Button::new("code-account-token-page")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Xs)
                        .text_size(11.5)
                        .on_click(move |_, _, cx| cx.open_url(&page))
                        .child(with_icon("external-link", "Abrir".into()))
                }))
                .into_any_element(),
            step("2", "Cole o token aqui", cx).into_any_element(),
            field(
                "code-account-token",
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.0))
                    .child(Icon::new("key-round").size(14.0).color(muted))
                    .child(input),
                cx,
            )
            .into_any_element(),
        ];
        body.extend(self.error.clone().map(|error| failure(error, cx)));
        body.push(quiet(kept, cx));
        let empty = self.token.read(cx).text().trim().is_empty();
        Sheet {
            id: "code-account-token-sheet",
            title: format!("Entrar no {} da empresa", self.forge.label()),
            subtitle: self.host.clone(),
            body,
            footer: vec![
                self.cancel(cx),
                action("code-account-token-send", true)
                    .disabled(empty || sending)
                    .on_click(cx.listener(|this, _, _, cx| this.send_token(cx)))
                    .child(if sending { "Entrando" } else { "Entrar" })
                    .into_any_element(),
            ],
            focus: Some(self.token.focus_handle(cx)),
        }
    }
}

fn with_icon(icon: &'static str, text: String) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(Icon::new(icon).size(13.0))
        .child(text)
}

impl Render for CodeSignIn {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sheet = match self.step.clone() {
            Step::Choose => self.choose_sheet(cx),
            Step::Opening | Step::Code(_) => self.code_sheet(cx),
            Step::Token { page, sending } => self.token_sheet(page, sending, cx),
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
