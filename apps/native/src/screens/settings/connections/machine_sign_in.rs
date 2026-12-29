//! "Entrar" on a machine (`docs/mockups/provedores-preparar-maquina.html`,
//! screen 3, local): the machine runs the CLI's own login and this dialog
//! shows what the person needs here. Codex gives a one-time code
//! (shown big, copied as the browser opens); Claude a link whose page shows
//! a code to paste back; Grok and Cursor a link the CLI waits on. It closes
//! itself once the machine says the login ended. "Usar o terminal da VPS"
//! falls back to the CLI's login in a shell of the machine. The same dialog
//! signs a named account of the machine in, and "Adicionar conta do Claude
//! na VPS" adds one: it asks the account's name too.

use crate::i18n::{heard, say, say_with};
use std::time::Duration;

use gpui::{
    AnyElement, ClipboardItem, Context, Entity, EventEmitter, FontWeight, Subscription, Task,
    Window, div, prelude::*, px,
};

use crate::data::desktop_api::DesktopApi;
use crate::data::machine_sign_in::{Flow, Kind, State, kind};
use crate::project::ProviderIcon;
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::text_input::{TextInput, TextInputEvent};
use crate::ui::{Button, ButtonSize, ButtonVariant, Dialog, Icon, spinner};

const POLL: Duration = Duration::from_millis(1500);

pub(in crate::screens::settings) enum SignInEvent {
    /// The machine says it is signed in.
    SignedIn,
    /// "Usar o terminal da VPS", or the machine's DCC has no such login.
    UseTerminal,
    Closed,
}

/// The account a login is for: one the machine keeps, or one just made by
/// "Adicionar conta" (named when it ends, removed when it does not).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::screens::settings) enum ForAccount {
    Existing(String),
    New(String),
}

impl ForAccount {
    fn id(&self) -> &str {
        match self {
            ForAccount::Existing(id) | ForAccount::New(id) => id,
        }
    }
}

pub(in crate::screens::settings) struct MachineSignIn {
    provider_id: String,
    account: Option<ForAccount>,
    /// "Nome da conta" of a new account.
    name: Entity<TextInput>,
    label: String,
    machine: String,
    api: DesktopApi,
    flow: Option<Flow>,
    /// Asking the machine failed before any login started.
    error: Option<String>,
    /// The link was opened here once (Claude, Grok, Cursor open it alone).
    opened: bool,
    code: Entity<TextInput>,
    sending: bool,
    closed: bool,
    _code_events: Subscription,
    _follow: Option<Task<()>>,
}

impl EventEmitter<SignInEvent> for MachineSignIn {}

impl MachineSignIn {
    pub fn new(
        provider_id: String,
        account: Option<ForAccount>,
        label: String,
        machine: String,
        api: DesktopApi,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let code = cx.new(|cx| {
            TextInput::new(window, cx).with_placeholder(say("machines.signIn.pasteHere"))
        });
        let name = cx.new(|cx| {
            TextInput::new(window, cx).with_placeholder(say("machines.signIn.accountExample"))
        });
        let code_events = cx.subscribe(&code, |this: &mut Self, _, event, cx| match event {
            TextInputEvent::Submitted => this.send_code(cx),
            TextInputEvent::Changed => cx.notify(),
            _ => {}
        });
        let mut dialog = Self {
            provider_id,
            account,
            name,
            label,
            machine,
            api,
            flow: None,
            error: None,
            opened: false,
            code,
            sending: false,
            closed: false,
            _code_events: code_events,
            _follow: None,
        };
        dialog.start(cx);
        dialog
    }

    /// The new account and the name typed for it.
    pub(in crate::screens::settings) fn new_account(
        &self,
        cx: &gpui::App,
    ) -> Option<(String, String)> {
        match &self.account {
            Some(ForAccount::New(id)) => {
                Some((id.clone(), self.name.read(cx).text().trim().to_string()))
            }
            _ => None,
        }
    }

    #[cfg(test)]
    pub(in crate::screens::settings) fn type_for_test(
        &mut self,
        code: &str,
        name: &str,
        cx: &mut Context<Self>,
    ) {
        self.code.update(cx, |input, cx| input.set_text(code, cx));
        self.name.update(cx, |input, cx| input.set_text(name, cx));
        cx.notify();
    }

    fn kind(&self) -> Kind {
        kind(&self.provider_id).unwrap_or(Kind::Link)
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.flow = None;
        self.error = None;
        self.opened = false;
        self.sending = false;
        let (api, provider) = (self.api.clone(), self.provider_id.clone());
        let account = self
            .account
            .as_ref()
            .map(|account| account.id().to_string());
        self._follow = Some(cx.spawn(async move |this, cx| {
            let started = cx
                .background_executor()
                .spawn({
                    let api = api.clone();
                    async move { api.machine_sign_in(&provider, account.as_deref()) }
                })
                .await;
            let mut flow = match started {
                Ok(flow) => flow,
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        // An older DCC there: its login runs in a shell.
                        if missing(&error) {
                            cx.emit(SignInEvent::UseTerminal);
                        } else {
                            this.error = Some(heard(&error.to_string()));
                            cx.notify();
                        }
                    });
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
                let id = flow.id.clone();
                let api = api.clone();
                match cx
                    .background_executor()
                    .spawn(async move { api.machine_sign_in_status(&id) })
                    .await
                {
                    Ok(now) => flow = now,
                    // A short drop of the channel: ask again.
                    Err(error) if missing(&error) => {
                        flow.state = State::Failed {
                            message: say("machines.signIn.gone"),
                        };
                    }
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
        if let State::Prompt { url, .. } = &flow.state {
            // Nothing to copy first: the link opens here on its own.
            if !self.opened && self.kind() != Kind::OneTimeCode {
                self.opened = true;
                cx.open_url(url);
            }
        }
        if matches!(flow.state, State::Failed { .. }) {
            self.sending = false;
        }
        let signed_in = flow.state == State::SignedIn;
        self.flow = Some(flow);
        if signed_in {
            self.closed = true;
            cx.emit(SignInEvent::SignedIn);
        }
        cx.notify();
    }

    fn url(&self) -> Option<String> {
        match &self.flow.as_ref()?.state {
            State::Prompt { url, .. } => Some(url.clone()),
            _ => None,
        }
    }

    fn copy_and_open(&mut self, cx: &mut Context<Self>) {
        let Some(State::Prompt { url, user_code, .. }) = self.flow.as_ref().map(|f| &f.state)
        else {
            return;
        };
        if let Some(code) = user_code {
            cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
        }
        cx.open_url(url);
        self.opened = true;
        cx.notify();
    }

    fn send_code(&mut self, cx: &mut Context<Self>) {
        let code = self.code.read(cx).text().trim().to_string();
        let Some(flow) = self.flow.as_ref() else {
            return;
        };
        if code.is_empty() || self.sending || !matches!(flow.state, State::Prompt { .. }) {
            return;
        }
        self.sending = true;
        cx.notify();
        let (api, id) = (self.api.clone(), flow.id.clone());
        cx.spawn(async move |this, cx| {
            let sent = cx
                .background_executor()
                .spawn(async move { api.machine_sign_in_code(&id, &code) })
                .await;
            let _ = this.update(cx, |this, cx| match sent {
                Ok(flow) => this.saw(flow, cx),
                Err(error) => {
                    this.sending = false;
                    this.error = Some(heard(&error.to_string()));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn cancel_on_machine(&mut self, cx: &mut Context<Self>) {
        self._follow = None;
        if let Some(flow) = self.flow.as_ref().filter(|flow| !flow.state.ended()) {
            let (api, id) = (self.api.clone(), flow.id.clone());
            cx.background_executor()
                .spawn(async move {
                    let _ = api.machine_sign_in_cancel(&id);
                })
                .detach();
        }
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.cancel_on_machine(cx);
        cx.emit(SignInEvent::Closed);
    }

    fn use_terminal(&mut self, cx: &mut Context<Self>) {
        self.closed = true;
        self.cancel_on_machine(cx);
        cx.emit(SignInEvent::UseTerminal);
    }
}

/// The round number before each step (`.num`), or a check once done.
fn step(number: Option<&'static str>, cx: &gpui::App) -> AnyElement {
    let theme = cx.theme();
    let colors = &theme.colors;
    let done = StateTone::Done.text(theme);
    div()
        .flex_none()
        .size(px(20.0))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .map(|badge| match number {
            Some(number) => badge.bg(colors.muted).child(number),
            None => badge
                .bg(done.opacity(0.16))
                .child(Icon::new("check").size(12.0).stroke(2.4).color(done)),
        })
        .into_any_element()
}

fn step_row(number: Option<&'static str>, text: &str, cx: &gpui::App) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .text_size(px(12.5))
        .child(step(number, cx))
        .child(div().flex_1().min_w_0().child(text.to_string()))
}

/// The provider's mark in the 40px box of the sheet's header (`.pvbox.lg`).
pub(in crate::screens::settings) fn mark_box(
    provider_id: &str,
    size: f32,
    cx: &gpui::App,
) -> AnyElement {
    let colors = &cx.theme().colors;
    let mark = if provider_id == "aws" {
        Icon::new("cloud")
            .size(size * 0.5)
            .color(colors.foreground)
            .into_any_element()
    } else {
        ProviderIcon::new(provider_id)
            .size(size * 0.55)
            .into_any_element()
    };
    div()
        .flex_none()
        .size(px(size))
        .rounded(px(if size >= 40.0 { 11.0 } else { 8.0 }))
        .border_1()
        .border_color(colors.border)
        .bg(colors.card)
        .flex()
        .items_center()
        .justify_center()
        .child(mark)
        .into_any_element()
}

impl MachineSignIn {
    /// What the login needs, and "3 Nome da conta" for a new account.
    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        let steps = self.steps(cx);
        let prompting = matches!(
            self.flow.as_ref().map(|flow| &flow.state),
            Some(State::Prompt { .. })
        );
        if !prompting || !matches!(self.account, Some(ForAccount::New(_))) {
            return steps;
        }
        let colors = cx.theme().colors.clone();
        div()
            .flex()
            .flex_col()
            .child(steps)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(22.0))
                    .pb(px(16.0))
                    .mt(px(-2.0))
                    .child(step_row(Some("3"), &say("machines.signIn.accountName"), cx).mb(px(8.0)))
                    .child(
                        div()
                            .debug_selector(|| "machine-sign-in-name".into())
                            .flex()
                            .items_center()
                            .h(px(32.0))
                            .px(px(10.0))
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(colors.border)
                            .bg(colors.background)
                            .text_size(px(12.5))
                            .child(self.name.clone()),
                    ),
            )
            .into_any_element()
    }

    fn steps(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let mono = cx.theme().fonts.mono.clone();
        let column = div().flex().flex_col().px(px(22.0)).pb(px(16.0));
        let state = self.flow.as_ref().map(|flow| flow.state.clone());
        let failure = match (&self.error, &state) {
            (Some(error), _) => Some(error.clone()),
            (_, Some(State::Failed { message })) => Some(heard(message)),
            _ => None,
        };
        if let Some(message) = failure {
            return column
                .child(
                    div()
                        .debug_selector(|| "machine-sign-in-failed".into())
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_color(colors.destructive)
                        .child(message),
                )
                .into_any_element();
        }
        let Some(State::Prompt {
            user_code,
            needs_code,
            ..
        }) = state.clone()
        else {
            return column
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .text_size(px(12.0))
                        .text_color(colors.muted_foreground)
                        .child(spinner("machine-sign-in-starting", 13.0))
                        .child(if state == Some(State::Verifying) {
                            say_with("machines.signIn.verifying", &[("machine", &self.machine)])
                        } else {
                            say_with("machines.signIn.opening", &[("machine", &self.machine)])
                        }),
                )
                .into_any_element();
        };
        if let Some(code) = user_code {
            let shown = code.replace('-', "\u{2011}");
            return column
                .child(step_row(Some("1"), &say("machines.signIn.copyCode"), cx).mb(px(8.0)))
                .child(
                    div()
                        .debug_selector(|| "machine-sign-in-code".into())
                        .py(px(14.0))
                        .rounded(px(12.0))
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.muted.opacity(0.35))
                        .flex()
                        .justify_center()
                        .font_family(mono)
                        .text_size(px(26.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(spaced(&shown)),
                )
                .child(
                    step_row(Some("2"), &say("machines.signIn.confirmHere"), cx)
                        .mt(px(14.0))
                        .mb(px(8.0)),
                )
                .child(
                    Button::new("machine-sign-in-copy-open")
                        .stretch()
                        .on_click(cx.listener(|this, _, _, cx| this.copy_and_open(cx)))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(6.0))
                                .text_size(px(12.5))
                                .child(Icon::new("copy").size(14.0))
                                .child(say("machines.signIn.copyAndOpen")),
                        ),
                )
                .into_any_element();
        }
        let again = Button::new("machine-sign-in-open-again")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .text_size(11.5)
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(url) = this.url() {
                    cx.open_url(&url);
                }
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .child(Icon::new("arrow-up-right").size(13.0))
                    .child(say("machines.signIn.openAgain")),
            );
        let opened = div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(step(None, cx))
            .child(
                div()
                    .flex_1()
                    .text_size(px(12.5))
                    .text_color(colors.muted_foreground)
                    .child(say("machines.signIn.opened")),
            )
            .child(again);
        if !needs_code {
            return column.child(opened).into_any_element();
        }
        column
            .child(opened.mb(px(6.0)))
            .child(
                step_row(
                    Some("2"),
                    &say_with("machines.signIn.pasteCode", &[("label", &self.label)]),
                    cx,
                )
                .mb(px(8.0)),
            )
            .child(
                div()
                    .debug_selector(|| "machine-sign-in-paste".into())
                    .flex()
                    .items_center()
                    .h(px(32.0))
                    .px(px(10.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(colors.foreground)
                    .bg(colors.background)
                    .text_size(px(12.0))
                    .font_family(cx.theme().fonts.mono.clone())
                    .child(self.code.clone()),
            )
            .into_any_element()
    }

    fn footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let state = self.flow.as_ref().map(|flow| flow.state.clone());
        let failed = self.error.is_some() || matches!(state, Some(State::Failed { .. }));
        // A shell logs the machine's own login in, not one of its accounts.
        let terminal = self.account.is_none().then(|| {
            Button::new("machine-sign-in-terminal")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .text_size(11.5)
                .on_click(cx.listener(|this, _, _, cx| this.use_terminal(cx)))
                .child(say_with(
                    "machines.signIn.useTerminal",
                    &[("machine", &self.machine)],
                ))
        });
        let bar = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(22.0))
            .py(px(12.0))
            .border_t_1()
            .border_color(colors.border)
            .bg(colors.muted.opacity(0.25));
        if failed {
            return bar
                .child(div().flex_1())
                .children(terminal)
                .child(
                    Button::new("machine-sign-in-retry")
                        .size(ButtonSize::Sm)
                        .text_size(12.0)
                        .on_click(cx.listener(|this, _, _, cx| this.start(cx)))
                        .child(say("machines.common.retry")),
                )
                .into_any_element();
        }
        if matches!(
            state,
            Some(State::Prompt {
                needs_code: true,
                ..
            })
        ) || self.sending
        {
            let empty = self.code.read(cx).text().trim().is_empty();
            return bar
                .child(div().flex_1())
                .child(
                    Button::new("machine-sign-in-cancel")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .text_size(12.0)
                        .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
                        .child(say("machines.common.cancel")),
                )
                .child(
                    Button::new("machine-sign-in-send")
                        .size(ButtonSize::Sm)
                        .text_size(12.0)
                        .disabled(empty || self.sending)
                        .on_click(cx.listener(|this, _, _, cx| this.send_code(cx)))
                        .child(if self.sending {
                            say("machines.signIn.signingIn")
                        } else {
                            say("machines.common.signIn")
                        }),
                )
                .into_any_element();
        }
        bar.child(spinner("machine-sign-in-waiting", 12.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(colors.muted_foreground)
                    .child(say_with(
                        "machines.signIn.waiting",
                        &[("machine", &self.machine)],
                    )),
            )
            .children(terminal.map(|terminal| div().flex_none().child(terminal)))
            .into_any_element()
    }
}

/// The machine's DCC has no such route (older than this).
fn missing(error: &crate::data::desktop_api::ApiError) -> bool {
    matches!(error, crate::data::desktop_api::ApiError::Failed(text) if text == "HTTP 404")
}

/// `letter-spacing: .18em` of the code, as thin gaps between its letters.
fn spaced(code: &str) -> String {
    code.chars()
        .map(String::from)
        .collect::<Vec<_>>()
        .join("\u{2009}")
}

impl Render for MachineSignIn {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        let close = cx.entity().downgrade();
        let close_button = cx.entity().downgrade();
        let adding = matches!(self.account, Some(ForAccount::New(_)));
        let title = if self.provider_id == "aws" {
            say_with("machines.signIn.titleAws", &[("machine", &self.machine)])
        } else if adding {
            say_with(
                "machines.signIn.titleAdd",
                &[("label", &self.label), ("machine", &self.machine)],
            )
        } else {
            say_with(
                "machines.signIn.title",
                &[("label", &self.label), ("machine", &self.machine)],
            )
        };
        let subtitle = if adding {
            say("machines.signIn.addHint")
        } else {
            say_with("machines.signIn.keptThere", &[("machine", &self.machine)])
        };
        let body = self.body(cx);
        let footer = self.footer(cx);
        Dialog::new("machine-sign-in", move |_, cx| {
            let _ = close.update(cx, |this, cx| this.close(cx));
        })
        .max_width(430.0)
        .padding(0.0)
        .gap(0.0)
        .close_button(false)
        .child(
            div()
                .debug_selector(|| "machine-sign-in".into())
                .flex()
                .items_start()
                .gap(px(12.0))
                .px(px(22.0))
                .pt(px(18.0))
                .pb(px(12.0))
                .child(mark_box(&self.provider_id, 40.0, cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .child(
                            div()
                                .mt(px(3.0))
                                .text_size(px(12.0))
                                .text_color(colors.muted_foreground)
                                .child(subtitle),
                        ),
                )
                .child(
                    Button::new("machine-sign-in-close")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::IconXs)
                        .on_click(move |_, _, cx| {
                            let _ = close_button.update(cx, |this, cx| this.close(cx));
                        })
                        .child(Icon::new("x").size(14.0)),
                ),
        )
        .child(body)
        .child(footer)
    }
}

/// The dialog open over the page.
pub(in crate::screens::settings) struct Open {
    pub(in crate::screens::settings) dialog: Entity<MachineSignIn>,
    _events: Subscription,
}

impl super::super::Settings {
    /// "Entrar" for `provider_id` on the machine: its
    /// own login, shown here; the shell where its DCC cannot.
    pub(in crate::screens::settings) fn sign_in_on_machine(
        &mut self,
        machine_id: &str,
        provider_id: &str,
        label: &str,
        account: Option<ForAccount>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(api) = self.general.api() else {
            return;
        };
        if self.connections.machines.sign_in.is_some() {
            return;
        }
        let machine = self.machine_display_name(machine_id);
        let api = api.on_machine(machine_id);
        // The command kept on that this signs in to AWS.
        let kept_on = match &account {
            Some(ForAccount::Existing(item)) if provider_id == "aws" => Some(item.clone()),
            _ => None,
        };
        let dialog = cx.new(|cx| {
            MachineSignIn::new(
                provider_id.to_string(),
                account,
                label.to_string(),
                machine.clone(),
                api,
                window,
                cx,
            )
        });
        let (id, provider, label) = (
            machine_id.to_string(),
            provider_id.to_string(),
            label.to_string(),
        );
        let events = cx.subscribe_in(
            &dialog,
            window,
            move |settings, dialog, event, window, cx| {
                settings.connections.machines.sign_in = None;
                // A new account is named once in, and goes when it never was.
                if let Some((account, name)) = dialog.read(cx).new_account(cx) {
                    let signed_in = matches!(event, SignInEvent::SignedIn);
                    settings.end_new_machine_account(&id, account, name, signed_in, cx);
                    if !signed_in {
                        if matches!(event, SignInEvent::UseTerminal) {
                            crate::ui::Toaster::error(
                                super::super::providers::older_machine("HTTP 404".into()),
                                cx,
                            );
                        }
                        cx.notify();
                        return;
                    }
                }
                match event {
                    SignInEvent::SignedIn if kept_on.is_some() => {
                        let item = kept_on.clone().unwrap_or_default();
                        settings.turn_always_on(id.clone(), item, true, cx);
                    }
                    SignInEvent::SignedIn => {
                        crate::ui::Toaster::success(
                            say_with(
                                "machines.signIn.done",
                                &[("label", &label), ("machine", &machine)],
                            ),
                            cx,
                        );
                        settings.load_machine_agents(id.clone(), cx);
                        if settings.providers.machine.place.as_deref() == Some(id.as_str()) {
                            settings.load_machine_providers(cx);
                        }
                    }
                    SignInEvent::UseTerminal => {
                        if let Some(command) = terminal_login(&provider) {
                            let verb = say("machines.setup.signInTo");
                            settings
                                .run_on_machine(&id, &provider, &label, &verb, command, window, cx);
                        }
                    }
                    SignInEvent::Closed => {}
                }
                cx.notify();
            },
        );
        self.connections.machines.sign_in = Some(Open {
            dialog,
            _events: events,
        });
        cx.notify();
    }

    /// "Adicionar conta na VPS": the machine keeps a new account of the
    /// agent, and the dialog signs it in and asks its name.
    pub(in crate::screens::settings) fn add_machine_account(
        &mut self,
        machine_id: &str,
        provider_id: &str,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(api) = self.general.api() else {
            return;
        };
        if self.connections.machines.sign_in.is_some() || self.providers.machine.adding_account {
            return;
        }
        self.providers.machine.adding_account = true;
        cx.notify();
        let (machine, provider, label) = (
            machine_id.to_string(),
            provider_id.to_string(),
            label.to_string(),
        );
        let api = api.on_machine(machine_id);
        cx.spawn_in(window, async move |this, cx| {
            let asked = provider.clone();
            let named = say("machines.signIn.newAccount");
            let made = cx
                .background_executor()
                .spawn(async move { api.create_provider_account(&asked, &named) })
                .await;
            let _ = this.update_in(cx, |settings, window, cx| {
                settings.providers.machine.adding_account = false;
                match made {
                    Ok(account) => settings.sign_in_on_machine(
                        &machine,
                        &provider,
                        &label,
                        Some(ForAccount::New(account.id)),
                        window,
                        cx,
                    ),
                    Err(error) => crate::ui::Toaster::error(
                        super::super::providers::older_machine(error.to_string()),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The new account's login ended: named as typed, or removed.
    fn end_new_machine_account(
        &mut self,
        machine_id: &str,
        account: String,
        name: String,
        signed_in: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(api) = self.general.api() else {
            return;
        };
        let api = api.on_machine(machine_id);
        let machine = machine_id.to_string();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .spawn(async move {
                    if !signed_in {
                        let _ = api.remove_provider_account(&account);
                    } else if !name.is_empty() {
                        let _ = api.rename_provider_account(&account, &name);
                    }
                })
                .await;
            let _ = this.update(cx, |settings, cx| {
                if settings.providers.machine.place.as_deref() == Some(machine.as_str()) {
                    settings.load_machine_providers(cx);
                }
            });
        })
        .detach();
    }

    pub(in crate::screens::settings) fn machine_sign_in_dialog(&self) -> Option<AnyElement> {
        let open = self.connections.machines.sign_in.as_ref()?;
        Some(open.dialog.clone().into_any_element())
    }
}

/// The login in a shell of the machine.
pub(super) fn terminal_login(provider_id: &str) -> Option<&'static str> {
    crate::data::machine_agents::login_command(provider_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_reads_with_gaps_and_every_login_has_a_shell() {
        assert_eq!(spaced("AB-1"), "A\u{2009}B\u{2009}-\u{2009}1");
        for id in ["codex", "claude_code", "grok", "cursor"] {
            assert!(kind(id).is_some() && terminal_login(id).is_some(), "{id}");
        }
    }
}
