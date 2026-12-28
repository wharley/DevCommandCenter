//! "Adicionar conta" and what follows it: which host, then the one-time
//! code its page asks for, or a token pasted (a GitLab of one's own). The
//! computer that keeps the account checks the host before anything is asked
//! of the person, and runs the login itself.

use std::time::Duration;

use gpui::{
    AppContext, ClipboardItem, Context, Entity, EventEmitter, Focusable, Subscription, Task, Window,
};

use super::Where;
use crate::data::code_accounts::{CodeHost, HostCheck, Way};
use crate::data::desktop_api::{ApiError, DesktopApi};
use crate::data::forge_cli::Forge;
use crate::data::machine_sign_in::{Flow, State};
use crate::ui::text_input::{TextInput, TextInputEvent};

const POLL: Duration = Duration::from_millis(1500);
/// An address is checked once the typing stops.
const SETTLE: Duration = Duration::from_millis(600);

pub(crate) enum CodeSignInEvent {
    /// Signed in on this host.
    SignedIn(String),
    Closed,
}

/// What the sheet opens on.
#[derive(Clone, Debug)]
pub(crate) enum Ask {
    /// "Adicionar conta", with the hosts this Mac's projects use.
    Any(Vec<CodeHost>),
    /// "Entrar", "Outra conta", "Entrar de novo".
    Host(Forge, String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    Github,
    Gitlab,
    /// A company's host some project uses, by its place in `known`.
    Known(usize),
    Company,
}

/// The company's address, as the computer finds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Typed {
    Nothing,
    Checking,
    Found(HostCheck),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Choose,
    /// Asking what the host is.
    Opening,
    Code(Option<Flow>),
    Token {
        page: Option<String>,
        sending: bool,
    },
}

pub(crate) struct CodeSignIn {
    pub(super) api: DesktopApi,
    pub(super) place: Where,
    pub(super) step: Step,
    pub(super) choice: Choice,
    pub(super) known: Vec<CodeHost>,
    pub(super) typed: Typed,
    pub(super) forge: Forge,
    pub(super) host: String,
    /// Why the current step stopped.
    pub(super) error: Option<String>,
    pub(super) copied: bool,
    pub(super) address: Entity<TextInput>,
    pub(super) token: Entity<TextInput>,
    closed: bool,
    _typing: Option<Task<()>>,
    _work: Option<Task<()>>,
    _inputs: [Subscription; 2],
}

impl EventEmitter<CodeSignInEvent> for CodeSignIn {}

/// What the person reads of an error, an older machine's included.
pub(crate) fn words(error: &ApiError, cx: &gpui::App) -> String {
    match error {
        ApiError::Failed(text) if text == "HTTP 404" || text.contains("not available remotely") => {
            "O DCC da máquina ainda não deixa fazer isso daqui. Atualize o DCC lá.".into()
        }
        error => error.text(cx),
    }
}

impl CodeSignIn {
    pub(crate) fn new(
        api: DesktopApi,
        place: Where,
        ask: Ask,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let address =
            cx.new(|cx| TextInput::new(window, cx).with_placeholder("gitlab.suaempresa.com.br"));
        let token = cx.new(|cx| {
            TextInput::new(window, cx)
                .masked()
                .with_placeholder("Token de acesso")
        });
        let inputs = [
            cx.subscribe(&address, |this: &mut Self, _, event, cx| match event {
                TextInputEvent::Changed => this.address_typed(cx),
                TextInputEvent::Submitted => this.go_on(cx),
                _ => {}
            }),
            cx.subscribe(&token, |this: &mut Self, _, event, cx| match event {
                TextInputEvent::Changed => cx.notify(),
                TextInputEvent::Submitted => this.send_token(cx),
                _ => {}
            }),
        ];
        let mut sheet = Self {
            api,
            place,
            step: Step::Choose,
            choice: Choice::Github,
            known: Vec::new(),
            typed: Typed::Nothing,
            forge: Forge::Github,
            host: String::new(),
            error: None,
            copied: false,
            address,
            token,
            closed: false,
            _typing: None,
            _work: None,
            _inputs: inputs,
        };
        match ask {
            Ask::Host(forge, host) => sheet.enter(forge, host, cx),
            // The public ones have their own options.
            Ask::Any(hosts) => {
                sheet.known = hosts
                    .into_iter()
                    .filter(|used| used.host != used.provider.default_host())
                    .collect()
            }
        }
        sheet
    }

    #[cfg(test)]
    pub(crate) fn token_page(&self) -> Option<String> {
        match &self.step {
            Step::Token { page, .. } => page.clone(),
            _ => None,
        }
    }

    pub(super) fn choose(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        self.choice = choice;
        if choice == Choice::Company {
            window.focus(&self.address.focus_handle(cx), cx);
        }
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn company_for_test(
        &mut self,
        check: HostCheck,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose(Choice::Company, window, cx);
        self.address
            .update(cx, |input, cx| input.set_text(check.host.clone(), cx));
        self.typed = Typed::Found(check);
    }

    fn address_typed(&mut self, cx: &mut Context<Self>) {
        let host = self.address.read(cx).text().trim().to_string();
        self._typing = None;
        self.typed = Typed::Nothing;
        // "gitlab" alone is still being typed.
        if host
            .split_once('.')
            .is_some_and(|(name, rest)| !name.is_empty() && rest.len() > 1)
        {
            self.typed = Typed::Checking;
            let api = self.api.clone();
            self._typing = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SETTLE).await;
                let checked = cx
                    .background_executor()
                    .spawn(async move { api.check_code_host(&host) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.typed = match checked {
                        Ok(check) => Typed::Found(check),
                        Err(error) => Typed::Failed(words(&error, cx)),
                    };
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }

    /// Whether "Continuar" has where to go.
    pub(super) fn can_go_on(&self) -> bool {
        match (&self.choice, &self.typed) {
            (Choice::Company, Typed::Found(check)) => check.reaches && check.provider.is_some(),
            (Choice::Company, _) => false,
            _ => true,
        }
    }

    pub(super) fn go_on(&mut self, cx: &mut Context<Self>) {
        if self.step != Step::Choose || !self.can_go_on() {
            return;
        }
        match (self.choice, self.typed.clone()) {
            (Choice::Github, _) => self.enter(Forge::Github, "github.com".into(), cx),
            (Choice::Gitlab, _) => self.enter(Forge::Gitlab, "gitlab.com".into(), cx),
            (Choice::Known(index), _) => {
                if let Some(used) = self.known.get(index).cloned() {
                    self.enter(used.provider, used.host, cx);
                }
            }
            (Choice::Company, Typed::Found(check)) => self.found(check, cx),
            _ => {}
        }
    }

    fn enter(&mut self, forge: Forge, host: String, cx: &mut Context<Self>) {
        let public = host == forge.default_host();
        (self.forge, self.host) = (forge, host);
        self.error = None;
        if public {
            self.start_code(cx);
            return;
        }
        // The company's server says how one signs in to it.
        self.step = Step::Opening;
        let (api, asked) = (self.api.clone(), self.host.clone());
        self._work = Some(cx.spawn(async move |this, cx| {
            let checked = cx
                .background_executor()
                .spawn(async move { api.check_code_host(&asked) })
                .await;
            let _ = this.update(cx, |this, cx| match checked {
                Ok(check) => this.found(check, cx),
                Err(error) => this.stop(words(&error, cx), cx),
            });
        }));
        cx.notify();
    }

    fn found(&mut self, check: HostCheck, cx: &mut Context<Self>) {
        if !check.reaches {
            return self.stop(
                format!(
                    "{} não alcança {}. Pode ser VPN, túnel ou bloqueio de rede.",
                    self.place.itself(),
                    check.host
                ),
                cx,
            );
        }
        self.forge = check.provider.unwrap_or(self.forge);
        self.host = check.host;
        self.error = None;
        match check.way {
            Some(Way::Token) => {
                self.step = Step::Token {
                    page: check.token_page,
                    sending: false,
                };
                cx.notify();
            }
            _ => self.start_code(cx),
        }
    }

    fn stop(&mut self, message: String, cx: &mut Context<Self>) {
        self.error = Some(message);
        cx.notify();
    }

    fn start_code(&mut self, cx: &mut Context<Self>) {
        self.step = Step::Code(None);
        self.error = None;
        self.copied = false;
        let (api, forge, host) = (self.api.clone(), self.forge, self.host.clone());
        self._work = Some(cx.spawn(async move |this, cx| {
            let started = cx
                .background_executor()
                .spawn({
                    let api = api.clone();
                    async move { api.code_sign_in(forge, &host) }
                })
                .await;
            let mut flow = match started {
                Ok(flow) => flow,
                Err(error) => {
                    let _ = this.update(cx, |this, cx| this.stop(words(&error, cx), cx));
                    return;
                }
            };
            loop {
                let ended = flow.state.ended();
                let alive = this.update(cx, |this, cx| this.saw(flow.clone(), cx));
                if alive.is_err() || ended {
                    return;
                }
                cx.background_executor().timer(POLL).await;
                let (api, id) = (api.clone(), flow.id.clone());
                match cx
                    .background_executor()
                    .spawn(async move { api.machine_sign_in_status(&id) })
                    .await
                {
                    Ok(now) => flow = now,
                    Err(ApiError::Failed(text)) if text == "HTTP 404" => {
                        flow.state = State::Failed {
                            message: "Este login não existe mais. Comece de novo.".into(),
                        };
                    }
                    // A short drop of the channel: ask again.
                    Err(_) => {}
                }
            }
        }));
        cx.notify();
    }

    fn saw(&mut self, flow: Flow, cx: &mut Context<Self>) {
        if self.closed {
            return;
        }
        match &flow.state {
            State::Failed { message } => self.error = Some(message.clone()),
            State::Cancelled => self.error = Some("O login foi cancelado.".into()),
            State::SignedIn => return self.signed_in(cx),
            _ => {}
        }
        self.step = Step::Code(Some(flow));
        cx.notify();
    }

    fn signed_in(&mut self, cx: &mut Context<Self>) {
        self.closed = true;
        cx.emit(CodeSignInEvent::SignedIn(self.host.clone()));
    }

    /// The page and the code of the login, once the host gave them.
    pub(super) fn prompt(&self) -> Option<(String, String)> {
        match &self.step {
            Step::Code(Some(flow)) => match &flow.state {
                State::Prompt { url, user_code, .. } => {
                    Some((url.clone(), user_code.clone().unwrap_or_default()))
                }
                _ => None,
            },
            _ => None,
        }
    }

    pub(super) fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some((_, code)) = self.prompt() {
            cx.write_to_clipboard(ClipboardItem::new_string(code));
            self.copied = true;
            cx.notify();
        }
    }

    pub(super) fn send_token(&mut self, cx: &mut Context<Self>) {
        let typed = self.token.read(cx).text().trim().to_string();
        let Step::Token { sending, .. } = &mut self.step else {
            return;
        };
        if typed.is_empty() || *sending {
            return;
        }
        *sending = true;
        self.error = None;
        let (api, forge, host) = (self.api.clone(), self.forge, self.host.clone());
        self._work = Some(cx.spawn(async move |this, cx| {
            let sent = cx
                .background_executor()
                .spawn(async move { api.enter_with_token(forge, &host, &typed) })
                .await;
            let _ = this.update(cx, |this, cx| match sent {
                Ok(_) => {
                    this.token.update(cx, |input, cx| input.set_text("", cx));
                    this.signed_in(cx);
                }
                Err(error) => {
                    if let Step::Token { sending, .. } = &mut this.step {
                        *sending = false;
                    }
                    this.stop(words(&error, cx), cx);
                }
            });
        }));
        cx.notify();
    }

    /// "Tentar de novo", from where it stopped.
    pub(super) fn retry(&mut self, cx: &mut Context<Self>) {
        self.enter(self.forge, self.host.clone(), cx);
    }

    pub(crate) fn close(&mut self, cx: &mut Context<Self>) {
        if self.closed {
            return;
        }
        self.closed = true;
        self._work = None;
        if let Step::Code(Some(flow)) = &self.step
            && !flow.state.ended()
        {
            let (api, id) = (self.api.clone(), flow.id.clone());
            cx.background_executor()
                .spawn(async move {
                    let _ = api.machine_sign_in_cancel(&id);
                })
                .detach();
        }
        cx.emit(CodeSignInEvent::Closed);
    }
}
