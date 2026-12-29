//! "Deixar ligado na VPS": the command is pasted as it runs in a terminal;
//! its port is read from it, and "O que esse comando precisa" says what the
//! machine already has, what it installs on its own, and the AWS access,
//! which goes from a profile of this Mac or from a pasted key and is kept
//! only there. The same dialog changes or removes one.

use crate::i18n::{heard, say, say_with};
use std::path::PathBuf;
use std::time::Duration;

use dcc_infra::always_on::aws_profile::{self, Access, Lasts};
use dcc_infra::always_on::command::{self, Read};
use gpui::{
    AnyElement, Context, Entity, EventEmitter, Focusable, FontWeight, SharedString, StyledText,
    Subscription, Task, Window, div, prelude::*, px,
};

use super::super::machine_ready::{Check, item as need};
use crate::data::always_on::{Checked, Item, Wanted};
use crate::data::desktop_api::DesktopApi;
use crate::theme::tailwind as tw;
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::text_input::{TextInput, TextInputEvent};
use crate::ui::{Button, ButtonSize, ButtonVariant, Dialog, TextArea, TextAreaEvent};

const ONE_KEY: &str = "machines.alwaysOn.oneKey";
/// The machine is asked once the typing rests.
const REST: Duration = Duration::from_millis(350);

pub(super) enum Closed {
    Saved(Item),
    Removed(String),
    Left,
}

/// What it opens on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Focus {
    Command,
    Port,
    Key,
}

pub(in crate::screens::settings) struct AlwaysOnDialog {
    api: DesktopApi,
    machine: String,
    /// The one being changed.
    item: Option<Item>,
    /// Where `~/.aws` is.
    home: Option<PathBuf>,
    command: Entity<TextArea>,
    name: Entity<TextInput>,
    port: Entity<TextInput>,
    /// The person typed the port: the command's no longer replaces it.
    port_typed: bool,
    read: Read,
    checked: Option<Checked>,
    check_error: Option<String>,
    /// A profile of this Mac, to be sent.
    copied: Option<Access>,
    /// The profiles to choose from, when the command names none.
    choices: Vec<String>,
    /// "Colar chave": its fields are open.
    pasting: bool,
    key_id: Entity<TextInput>,
    secret: Entity<TextInput>,
    region: Entity<TextInput>,
    access_error: Option<String>,
    saving: bool,
    /// "Remover" asked once.
    confirming: bool,
    error: Option<String>,
    check: Option<Task<()>>,
    _inputs: Vec<Subscription>,
}

impl EventEmitter<Closed> for AlwaysOnDialog {}

fn port_of(text: &str) -> Option<u16> {
    text.trim().parse().ok().filter(|port| *port > 0)
}

impl AlwaysOnDialog {
    pub(super) fn new(
        api: DesktopApi,
        machine: String,
        item: Option<Item>,
        focus: Focus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let command = cx.new(|cx| {
            TextArea::new(window, cx)
                .with_placeholder("aws ssm start-session --target …")
                .with_max_height(112.0)
        });
        let name = cx.new(|cx| {
            TextInput::new(window, cx).with_placeholder(say("machines.alwaysOn.nameExample"))
        });
        let port = cx.new(|cx| TextInput::new(window, cx).with_placeholder("5544"));
        let key_id = cx.new(|cx| TextInput::new(window, cx).with_placeholder("AKIA…"));
        let secret = cx.new(|cx| TextInput::new(window, cx).masked());
        let region = cx.new(|cx| TextInput::new(window, cx).with_placeholder("us-east-1"));
        if let Some(item) = &item {
            command.update(cx, |area, cx| area.set_text(&item.command, cx));
            name.update(cx, |input, cx| input.set_text(item.name.clone(), cx));
            port.update(cx, |input, cx| input.set_text(item.port.to_string(), cx));
        }
        match focus {
            Focus::Command => window.focus(&command.focus_handle(cx), cx),
            Focus::Port => port.update(cx, |input, cx| input.focus_and_select_all(window, cx)),
            Focus::Key => window.focus(&key_id.focus_handle(cx), cx),
        }
        let mut inputs = vec![
            cx.subscribe(&command, |this, _, event, cx| match event {
                TextAreaEvent::Changed => this.command_changed(cx),
                TextAreaEvent::Cancelled => this.leave(cx),
                _ => {}
            }),
            cx.subscribe(&port, |this, _, event, cx| {
                if matches!(event, TextInputEvent::Changed) {
                    // Also heard when the command's port is filled in.
                    let text = this.port.read(cx).text().to_string();
                    let read = this.read.port.as_ref().map(|(port, _)| port.to_string());
                    this.port_typed = !text.trim().is_empty() && Some(text) != read;
                    this.ask_machine(cx);
                }
            }),
        ];
        for input in [&name, &port, &key_id, &secret, &region] {
            inputs.push(cx.subscribe(input, |this, _, event, cx| {
                if matches!(event, TextInputEvent::Cancelled) {
                    this.leave(cx);
                }
            }));
        }
        for input in [&name, &key_id, &secret, &region] {
            inputs.push(cx.subscribe(input, |_, _, event, cx| {
                if matches!(event, TextInputEvent::Changed) {
                    cx.notify();
                }
            }));
        }
        let read = item
            .as_ref()
            .map(|item| command::read(&item.command))
            .unwrap_or_default();
        let mut dialog = Self {
            api,
            machine,
            home: dirs::home_dir(),
            command,
            name,
            port,
            port_typed: false,
            read,
            checked: None,
            check_error: None,
            copied: None,
            choices: Vec::new(),
            pasting: focus == Focus::Key,
            key_id,
            secret,
            region,
            access_error: None,
            saving: false,
            confirming: false,
            error: None,
            check: None,
            item,
            _inputs: inputs,
        };
        if dialog.item.is_some() {
            dialog.ask_machine(cx);
        }
        dialog
    }

    /// "Cancelar" and Esc. A click outside does not close it: what was
    /// pasted would be lost.
    fn leave(&mut self, cx: &mut Context<Self>) {
        if !self.saving {
            cx.emit(Closed::Left);
        }
    }

    fn command_changed(&mut self, cx: &mut Context<Self>) {
        let before = std::mem::take(&mut self.read);
        self.read = command::read(self.command.read(cx).text());
        if !self.port_typed
            && let Some((port, _)) = &self.read.port
        {
            let port = port.to_string();
            self.port.update(cx, |input, cx| input.set_text(port, cx));
        }
        // A profile chosen for another one is not this command's.
        if before.profile != self.read.profile {
            self.copied = None;
            self.choices.clear();
            self.access_error = None;
        }
        self.ask_machine(cx);
    }

    fn port_now(&self, cx: &gpui::App) -> Option<u16> {
        port_of(self.port.read(cx).text())
    }

    /// Asks the machine what the command needs there.
    fn ask_machine(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let command = self.command.read(cx).text().trim().to_string();
        if command.is_empty() {
            self.checked = None;
            self.check = None;
            return;
        }
        let (api, port) = (self.api.clone(), self.port_now(cx));
        let id = self.item.as_ref().map(|item| item.id.clone());
        self.check = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            let checked = cx
                .background_executor()
                .spawn(async move { api.always_on_check(id.as_deref(), &command, port) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match checked {
                    Ok(checked) => {
                        this.checked = Some(checked);
                        this.check_error = None;
                    }
                    Err(error) => this.check_error = Some(heard(&error.to_string())),
                }
                cx.notify();
            });
        }));
    }

    fn copy_profile(&mut self, cx: &mut Context<Self>) {
        let Some(home) = self.home.clone() else {
            return;
        };
        self.access_error = None;
        match &self.read.profile {
            Some(name) => self.choose_profile(name.clone(), cx),
            None => {
                let mut names = aws_profile::profiles(&home);
                match names.len() {
                    0 => self.access_error = Some(say("machines.alwaysOn.noProfile")),
                    1 => self.choose_profile(names.remove(0), cx),
                    _ => {
                        self.pasting = false;
                        self.choices = names;
                    }
                }
                cx.notify();
            }
        }
    }

    fn choose_profile(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(home) = &self.home else {
            return;
        };
        self.pasting = false;
        match aws_profile::copy(home, &name) {
            Ok(access) => {
                self.copied = Some(access);
                self.choices.clear();
                self.access_error = None;
            }
            Err(error) => {
                self.copied = None;
                self.access_error = Some(error);
            }
        }
        cx.notify();
    }

    fn paste_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pasting = true;
        self.copied = None;
        self.choices.clear();
        self.access_error = None;
        window.focus(&self.key_id.focus_handle(cx), cx);
        cx.notify();
    }

    /// The access to send: the pasted key once both are there, or the
    /// copied profile.
    fn access(&self, cx: &gpui::App) -> Option<Access> {
        if !self.pasting {
            return self.copied.clone();
        }
        let region = self.region.read(cx).text().to_string();
        aws_profile::pasted(
            self.read.profile.as_deref(),
            self.key_id.read(cx).text(),
            self.secret.read(cx).text(),
            (!self.read.region).then_some(region.as_str()),
        )
        .ok()
        .filter(|_| self.read.region || !region.trim().is_empty())
    }

    /// The access the machine would use without a new one.
    fn kept_access(&self) -> Option<String> {
        self.checked.as_ref()?.aws.as_ref()?.access.clone()
    }

    pub(in crate::screens::settings) fn ready(&self, cx: &gpui::App) -> bool {
        let Some(checked) = &self.checked else {
            return false;
        };
        let access = checked.aws.is_none()
            || self.access(cx).is_some()
            || (!self.pasting && self.kept_access().is_some());
        !self.command.read(cx).text().trim().is_empty()
            && self.port_now(cx).is_some()
            && self.check_error.is_none()
            && checked.port_taken.is_none()
            && checked.missing.is_none()
            && access
            && !self.saving
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(port) = self.port_now(cx).filter(|_| self.ready(cx)) else {
            return;
        };
        let aws = self
            .checked
            .as_ref()
            .is_some_and(|checked| checked.aws.is_some());
        let wanted = Wanted {
            id: self.item.as_ref().map(|item| item.id.clone()),
            name: self.name.read(cx).text().to_string(),
            command: self.command.read(cx).text().to_string(),
            port,
            access: self.access(cx).filter(|_| aws),
        };
        self.saving = true;
        self.error = None;
        cx.notify();
        let api = self.api.clone();
        cx.spawn(async move |this, cx| {
            let saved = cx
                .background_executor()
                .spawn(async move { api.always_on_save(&wanted) })
                .await;
            let _ = this.update(cx, |this, cx| match saved {
                Ok(item) => cx.emit(Closed::Saved(item)),
                Err(error) => {
                    this.saving = false;
                    this.error = Some(heard(&error.to_string()));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.item.as_ref().map(|item| item.id.clone()) else {
            return;
        };
        if !self.confirming {
            self.confirming = true;
            cx.notify();
            return;
        }
        self.saving = true;
        cx.notify();
        let (api, gone) = (self.api.clone(), id.clone());
        cx.spawn(async move |this, cx| {
            let removed = cx
                .background_executor()
                .spawn(async move { api.always_on_remove(&id) })
                .await;
            let _ = this.update(cx, |this, cx| match removed {
                Ok(()) => cx.emit(Closed::Removed(gone)),
                Err(error) => {
                    this.saving = false;
                    this.error = Some(heard(&error.to_string()));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn port_need(&self, short: &str, cx: &gpui::App) -> AnyElement {
        let running = || Check::Running("always-on-checking".into());
        let typed = self.port_now(cx);
        let (mark, title, detail) = match (typed, &self.checked) {
            (None, _) => (
                Check::Todo,
                say("machines.alwaysOn.port"),
                say("machines.alwaysOn.portUnknown"),
            ),
            (Some(port), Some(checked)) => match &checked.port_taken {
                Some(who) => (
                    Check::Todo,
                    say_with(
                        "machines.alwaysOn.portTaken",
                        &[("port", &port), ("short", &short)],
                    ),
                    if who.is_empty() {
                        say("machines.alwaysOn.takenByOther")
                    } else {
                        say_with("machines.alwaysOn.takenBy", &[("who", &who)])
                    },
                ),
                None => (
                    Check::Done,
                    say_with(
                        "machines.alwaysOn.portFree",
                        &[("port", &port), ("short", &short)],
                    ),
                    match &self.read.port {
                        Some((read, _)) if *read == port => say("machines.alwaysOn.portRead"),
                        Some(_) => say("machines.alwaysOn.portSwapped"),
                        None => say("machines.alwaysOn.portChosen"),
                    },
                ),
            },
            (Some(port), None) => (
                running(),
                say_with("machines.alwaysOn.portNamed", &[("port", &port)]),
                say_with("machines.alwaysOn.portChecking", &[("short", &short)]),
            ),
        };
        need(mark, title, detail, None, cx)
    }

    fn access_need(&self, short: &str, cx: &mut Context<Self>) -> AnyElement {
        let fresh = self.access(cx);
        let (mark, detail) = match (&fresh, self.kept_access()) {
            (Some(access), _) => (
                Check::Done,
                match access.lasts {
                    Lasts::Key => access.label.clone(),
                    Lasts::Temporary => say_with(
                        "machines.alwaysOn.keyTemporary",
                        &[("label", &access.label)],
                    ),
                    Lasts::SignIn => {
                        say_with("machines.alwaysOn.keySignIn", &[("label", &access.label)])
                    }
                },
            ),
            (None, Some(kept)) if !self.pasting => (Check::Done, kept),
            _ => (
                Check::Todo,
                say_with("machines.alwaysOn.keptOn", &[("short", &short)]),
            ),
        };
        let button = |id: &'static str, label: String| {
            Button::new(id)
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Xs)
                .text_size(11.5)
                .disabled(self.saving)
                .child(label)
        };
        let buttons = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                button(
                    "always-on-copy-profile",
                    say("machines.alwaysOn.copyProfile"),
                )
                .on_click(cx.listener(|this, _, _, cx| this.copy_profile(cx))),
            )
            .child(
                button("always-on-paste-key", say("machines.alwaysOn.pasteKey"))
                    .on_click(cx.listener(|this, _, window, cx| this.paste_key(window, cx))),
            )
            .into_any_element();
        need(
            mark,
            say("machines.alwaysOn.awsAccess"),
            detail,
            Some(buttons),
            cx,
        )
    }

    /// Under the access's row: the profiles to choose from, the fields of a
    /// pasted key, or why a profile cannot go.
    fn access_more(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme();
        let colors = theme.colors.clone();
        let attention = StateTone::NeedsYou.text(theme);
        let column = div().flex().flex_col().gap(px(8.0)).pb(px(10.0));
        if let Some(error) = &self.access_error {
            return Some(
                column
                    .debug_selector(|| "always-on-access-error".into())
                    .pl(px(28.0))
                    .text_size(px(11.5))
                    .line_height(px(17.0))
                    .text_color(attention)
                    .child(error.clone())
                    .into_any_element(),
            );
        }
        if !self.choices.is_empty() {
            return Some(
                column
                    .debug_selector(|| "always-on-profiles".into())
                    .pl(px(28.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(colors.muted_foreground)
                            .child(say("machines.alwaysOn.whichProfile")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.0))
                            .children(self.choices.iter().map(|name| {
                                let chosen = name.clone();
                                Button::new(SharedString::from(format!("always-on-use-{name}")))
                                    .variant(ButtonVariant::Outline)
                                    .size(ButtonSize::Xs)
                                    .text_size(11.5)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.choose_profile(chosen.clone(), cx)
                                    }))
                                    .child(name.clone())
                            })),
                    )
                    .into_any_element(),
            );
        }
        if !self.pasting {
            return None;
        }
        let part = |text: String, id: &'static str, input: &Entity<TextInput>| {
            div()
                .flex_1()
                .min_w_0()
                .child(label(text, cx))
                .child(field(id, input, true, cx))
        };
        Some(
            column
                .debug_selector(|| "always-on-key".into())
                .flex_row()
                .pl(px(28.0))
                .child(part(
                    say("machines.alwaysOn.key"),
                    "always-on-key-id",
                    &self.key_id,
                ))
                .child(part(
                    say("machines.alwaysOn.secret"),
                    "always-on-key-secret",
                    &self.secret,
                ))
                .when(!self.read.region, |row| {
                    row.child(
                        div()
                            .flex_none()
                            .w(px(120.0))
                            .child(label(say("machines.alwaysOn.region"), cx))
                            .child(field("always-on-key-region", &self.region, true, cx)),
                    )
                })
                .into_any_element(),
        )
    }

    /// "O que esse comando precisa".
    fn needs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.command.read(cx).text().trim().is_empty() {
            return None;
        }
        let colors = cx.theme().colors.clone();
        let short = crate::data::machine_places::short(&self.machine);
        if let Some(error) = &self.check_error {
            return Some(
                div()
                    .debug_selector(|| "always-on-check-error".into())
                    .text_size(px(11.5))
                    .line_height(px(17.0))
                    .text_color(colors.destructive)
                    .child(say_with(
                        "machines.alwaysOn.checkFailed",
                        &[("machine", &self.machine), ("error", &error)],
                    ))
                    .into_any_element(),
            );
        }
        let mut rows = vec![self.port_need(&short, cx)];
        if let Some(checked) = &self.checked {
            if let Some(program) = &checked.missing {
                rows.push(need(
                    Check::Todo,
                    say_with("machines.alwaysOn.program", &[("program", &program)]),
                    say_with("machines.alwaysOn.programMissing", &[("short", &short)]),
                    None,
                    cx,
                ));
            }
            if let Some(aws) = &checked.aws {
                rows.push(need(
                    if aws.installed {
                        Check::Done
                    } else {
                        Check::Skip
                    },
                    say("machines.alwaysOn.awsPrograms"),
                    if aws.installed {
                        say_with("machines.alwaysOn.awsInstalled", &[("short", &short)])
                    } else {
                        say_with("machines.alwaysOn.awsMissing", &[("short", &short)])
                    },
                    None,
                    cx,
                ));
                let access = self.access_need(&short, cx);
                rows.push(
                    div()
                        .child(access)
                        .children(self.access_more(cx))
                        .into_any_element(),
                );
            }
        }
        Some(
            div()
                .debug_selector(|| "always-on-needs".into())
                .rounded(px(10.0))
                .border_1()
                .border_color(colors.border)
                .children(rows.into_iter().enumerate().map(|(at, row)| {
                    div()
                        .px(px(12.0))
                        .when(at > 0, |line| line.border_t_1().border_color(colors.border))
                        .child(row)
                }))
                .into_any_element(),
        )
    }

    fn footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let left = match (&self.error, &self.item) {
            (Some(error), _) => div()
                .text_color(colors.destructive)
                .child(error.clone())
                .into_any_element(),
            (None, Some(_)) => Button::new("always-on-remove")
                .variant(if self.confirming {
                    ButtonVariant::Destructive
                } else {
                    ButtonVariant::Ghost
                })
                .size(ButtonSize::Sm)
                .text_size(12.0)
                .disabled(self.saving)
                .on_click(cx.listener(|this, _, _, cx| this.remove(cx)))
                .child(if self.confirming {
                    say("machines.alwaysOn.confirmRemove")
                } else {
                    say("machines.alwaysOn.remove")
                })
                .into_any_element(),
            (None, None) => div()
                .text_color(colors.muted_foreground)
                .child(say("machines.alwaysOn.restarts"))
                .into_any_element(),
        };
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(22.0))
            .py(px(12.0))
            .border_t_1()
            .border_color(colors.border)
            .bg(colors.muted.opacity(0.25))
            .rounded_b(cx.theme().radius.dialog)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .text_size(px(11.5))
                    .line_height(px(17.0))
                    .child(left),
            )
            .child(
                Button::new("always-on-cancel")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .text_size(12.5)
                    .text_color(colors.muted_foreground)
                    .on_click(cx.listener(|this, _, _, cx| this.leave(cx)))
                    .child(say("machines.common.cancel")),
            )
            .child(
                Button::new("always-on-save")
                    .size(ButtonSize::Sm)
                    .text_size(12.5)
                    .disabled(!self.ready(cx))
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx)))
                    .child(if self.saving {
                        say("machines.alwaysOn.startingShort")
                    } else {
                        say("machines.alwaysOn.start")
                    }),
            )
            .into_any_element()
    }

    #[cfg(test)]
    pub(in crate::screens::settings) fn set_home(&mut self, home: PathBuf) {
        self.home = Some(home);
    }

    #[cfg(test)]
    pub(in crate::screens::settings) fn paste_for_test(
        &mut self,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        self.command.update(cx, |area, cx| area.set_text(text, cx));
    }

    #[cfg(test)]
    pub(in crate::screens::settings) fn port_for_test(&self, cx: &gpui::App) -> String {
        self.port.read(cx).text().to_string()
    }
}

fn label(text: String, cx: &gpui::App) -> AnyElement {
    div()
        .mb(px(5.0))
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(cx.theme().colors.foreground)
        .child(text)
        .into_any_element()
}

fn field(id: &'static str, input: &Entity<TextInput>, mono: bool, cx: &gpui::App) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .debug_selector(move || id.to_string())
        .flex()
        .items_center()
        .h(px(32.0))
        .px(px(11.0))
        .rounded(px(9.0))
        .border_1()
        .border_color(colors.border)
        .text_size(px(12.5))
        .when(mono, |field| {
            field
                .font_family(cx.theme().fonts.mono.clone())
                .text_size(px(11.5))
        })
        .child(div().flex_1().min_w_0().child(input.clone()))
        .into_any_element()
}

impl Render for AlwaysOnDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let colors = theme.colors.clone();
        let mono = theme.fonts.mono.clone();
        let close = cx.entity().downgrade();
        let needs = self.needs(cx);
        let footer = self.footer(cx);
        // What a key opens matters only where a key is kept.
        let warning = self
            .checked
            .as_ref()
            .is_some_and(|checked| checked.aws.is_some())
            && self
                .copied
                .as_ref()
                .is_none_or(|access| access.lasts != Lasts::SignIn);
        let title = match &self.item {
            Some(item) => item.name.clone(),
            None => say_with("machines.alwaysOn.title", &[("machine", &self.machine)]),
        };
        // The head and the footer stay in reach in a short window.
        let tallest = (f32::from(window.viewport_size().height) - 180.0).max(200.0);
        Dialog::new("always-on-dialog", move |_, cx| {
            let _ = close.update(cx, |this, cx| this.leave(cx));
        })
        .max_width(620.0)
        .padding(0.0)
        .gap(0.0)
        .close_button(false)
        .initial_focus(window.focused(cx).unwrap_or(self.command.focus_handle(cx)))
        .child(
            div()
                .debug_selector(|| "always-on-dialog".into())
                .px(px(22.0))
                .pt(px(18.0))
                .pb(px(10.0))
                .child(
                    div()
                        .truncate()
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(
                    div()
                        .mt(px(3.0))
                        .text_size(px(12.0))
                        .text_color(colors.muted_foreground)
                        .child(say("machines.alwaysOn.hint")),
                ),
        )
        .child(
            div()
                .id("always-on-body")
                .max_h(px(tallest))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .px(px(22.0))
                .pt(px(10.0))
                .pb(px(16.0))
                .child(
                    div()
                        .child(label(say("machines.alwaysOn.command"), cx))
                        .child(
                            div()
                                .debug_selector(|| "always-on-command".into())
                                .rounded(px(10.0))
                                .border_1()
                                .border_color(colors.border)
                                .bg(colors.muted.opacity(0.25))
                                .px(px(12.0))
                                .py(px(10.0))
                                .font_family(mono)
                                .text_size(px(11.5))
                                .line_height(px(18.0))
                                .child(self.command.clone()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(label(say("machines.alwaysOn.name"), cx))
                                .child(field("always-on-name", &self.name, false, cx)),
                        )
                        .child(
                            div()
                                .flex_none()
                                .w(px(130.0))
                                .child(label(say("machines.alwaysOn.port"), cx))
                                .child(field("always-on-port", &self.port, true, cx)),
                        ),
                )
                .children(needs.map(|needs| {
                    div()
                        .child(label(say("machines.alwaysOn.needs"), cx))
                        .child(needs)
                }))
                .when(warning, |body| {
                    body.child(
                        div()
                            .debug_selector(|| "always-on-warning".into())
                            .rounded(px(10.0))
                            .bg(tw::AMBER_500.alpha(0.12))
                            .px(px(12.0))
                            .py(px(9.0))
                            .text_size(px(11.5))
                            .line_height(px(17.0))
                            .child(
                                StyledText::new(SharedString::from(say_with(
                                    "machines.alwaysOn.keyWarning",
                                    &[
                                        ("oneKey", &ONE_KEY),
                                        (
                                            "machine",
                                            &crate::data::machine_places::short(&self.machine),
                                        ),
                                    ],
                                )))
                                .with_highlights([(0..ONE_KEY.len(), FontWeight::SEMIBOLD.into())]),
                            ),
                    )
                }),
        )
        .child(footer)
    }
}
