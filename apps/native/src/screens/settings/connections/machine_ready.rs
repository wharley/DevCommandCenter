//! "Preparar a VPS" (`docs/mockups/provedores-preparar-maquina.html`,
//! screen 2, local) and its pill "VPS pronta: 6 de 9 · Continuar": what the
//! machine did alone, what came from this Mac and what only the person
//! does, one button per row. It opens on its own when the machine ends
//! installing, and again from the pill. The row "Skills e regras pessoais"
//! comes with the slice that copies them.

use crate::i18n::{heard, say, say_with};
use std::collections::HashSet;

use gpui::{AnyElement, Context, Entity, FontWeight, SharedString, Window, div, prelude::*, px};

use super::super::Settings;
use super::machine_page::Agents;
use super::machines::Reach;
use crate::data::machine_prepare::GitStep;
use crate::data::machine_ready::{Action, Checklist, Mark, Row, checklist};
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::text_input::TextInput;
use crate::ui::{Button, ButtonSize, ButtonVariant, Dialog, Icon, spinner};

#[derive(Default)]
pub(in crate::screens::settings) struct Readiness {
    /// The machine whose sheet is open.
    open: Option<String>,
    /// Open the sheet once the agents are read again.
    open_after_read: HashSet<String>,
    /// Closed by the person this time: it does not open on its own again.
    dismissed: HashSet<String>,
    /// "Mudar" on the git name.
    git_edit: Option<GitEdit>,
    /// "Liberar" on "Navegador das tarefas".
    pub(super) browser: super::machine_browser::BrowserAllows,
}

struct GitEdit {
    name: Entity<TextInput>,
    email: Entity<TextInput>,
    saving: bool,
}

impl Settings {
    pub(in crate::screens::settings) fn machine_display_name(&self, machine_id: &str) -> String {
        let machines = &self.connections.machines;
        machines
            .list
            .iter()
            .find(|machine| machine.id == machine_id)
            .map(|machine| {
                super::machine_page::machine_name(machine, machines.reach.get(machine_id))
            })
            .unwrap_or_default()
    }

    /// What the machine still needs, once its agents and this Mac's are read.
    pub(in crate::screens::settings) fn machine_checklist(
        &self,
        machine_id: &str,
    ) -> Option<Checklist> {
        let machines = &self.connections.machines;
        let Some(Agents::Read(agents)) = machines.agents.get(machine_id) else {
            return None;
        };
        let uses = machines.prepare.mac_uses.as_deref()?;
        let hosts = self.code_cards(&Some(machine_id.to_string()));
        Some(checklist(
            &self.machine_display_name(machine_id),
            agents,
            &self.prepare_snapshot(machine_id),
            uses,
            &hosts.unwrap_or_default(),
        ))
    }

    /// The installs ended: the sheet opens once the agents are read again.
    pub(super) fn installs_ended(&mut self, machine_id: &str, cx: &mut Context<Self>) {
        let ready = &mut self.connections.machines.ready;
        if !ready.dismissed.contains(machine_id) {
            ready.open_after_read.insert(machine_id.to_string());
        }
        cx.notify();
    }

    /// Right after the machine's agents are read.
    pub(super) fn agents_read(&mut self, machine_id: &str, cx: &mut Context<Self>) {
        if self
            .connections
            .machines
            .ready
            .open_after_read
            .remove(machine_id)
            && self
                .machine_checklist(machine_id)
                .is_some_and(|list| list.left() > 0)
        {
            self.open_ready_sheet(machine_id, cx);
        }
    }

    pub(in crate::screens::settings) fn open_ready_sheet(
        &mut self,
        machine_id: &str,
        cx: &mut Context<Self>,
    ) {
        let ready = &mut self.connections.machines.ready;
        ready.open = Some(machine_id.to_string());
        ready.git_edit = None;
        cx.notify();
    }

    /// Provedores on `machine_id`, its "Preparar a VPS" open (the Browser's
    /// "Abrir Preparar a máquina").
    pub fn prepare_machine(&mut self, machine_id: &str, cx: &mut Context<Self>) {
        self.set_providers_place(Some(machine_id.to_string()), cx);
        self.open_ready_sheet(machine_id, cx);
    }

    pub(super) fn close_ready_sheet(&mut self, cx: &mut Context<Self>) {
        let ready = &mut self.connections.machines.ready;
        if let Some(id) = ready.open.take() {
            ready.dismissed.insert(id);
        }
        ready.git_edit = None;
        cx.notify();
    }

    /// "VPS pronta: 6 de 9 · Continuar", while something is left.
    pub(in crate::screens::settings) fn ready_pill(
        &self,
        machine_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let list = self.machine_checklist(machine_id)?;
        if list.left() == 0 {
            return None;
        }
        let colors = cx.theme().colors.clone();
        let id = machine_id.to_string();
        Some(
            div()
                .debug_selector(|| "machine-ready-pill".into())
                .ml_auto()
                .flex()
                .items_center()
                .gap(px(8.0))
                .h(px(30.0))
                .pl(px(10.0))
                .pr(px(6.0))
                .rounded(px(15.0))
                .border_1()
                .border_color(colors.border)
                .bg(colors.card)
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .child(ring(list.done, list.total, cx))
                .child(say_with(
                    "machines.ready.progress",
                    &[
                        ("machine", &self.machine_display_name(machine_id)),
                        ("done", &list.done),
                        ("total", &list.total),
                    ],
                ))
                .child(
                    Button::new("machine-ready-continue")
                        .size(ButtonSize::Xs)
                        .height(22.0)
                        .radius(11.0)
                        .text_size(11.5)
                        .on_click(
                            cx.listener(move |settings, _, _, cx| {
                                settings.open_ready_sheet(&id, cx)
                            }),
                        )
                        .child(say("machines.ready.continue")),
                )
                .into_any_element(),
        )
    }

    fn row_action(
        &mut self,
        machine_id: &str,
        row: &Row,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match row.action {
            Some(Action::SignIn) => {
                self.sign_in_on_machine(machine_id, &row.id, &row.label, None, window, cx)
            }
            Some(Action::Terminal) => {
                if let Some(command) = super::machine_sign_in::terminal_login(&row.id) {
                    self.run_on_machine(
                        machine_id,
                        &row.id,
                        &row.label,
                        &say("machines.ready.signInTo"),
                        command,
                        window,
                        cx,
                    );
                }
            }
            Some(Action::Install) => self.install_on_machine(machine_id, &row.id, cx),
            None => {}
        }
    }

    fn start_git_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (name, email) = match self
            .connections
            .machines
            .ready
            .open
            .as_deref()
            .map(|id| self.prepare_snapshot(id).git)
        {
            Some(Some(GitStep::Copied { name, email } | GitStep::Kept { name, email })) => {
                (name, email)
            }
            _ => self
                .connections
                .machines
                .prepare
                .mac_git
                .clone()
                .unwrap_or_default(),
        };
        let name_input =
            cx.new(|cx| TextInput::new(window, cx).with_placeholder(say("machines.ready.name")));
        let email_input =
            cx.new(|cx| TextInput::new(window, cx).with_placeholder(say("machines.ready.email")));
        name_input.update(cx, |input, cx| input.set_text(name, cx));
        email_input.update(cx, |input, cx| input.set_text(email, cx));
        self.connections.machines.ready.git_edit = Some(GitEdit {
            name: name_input,
            email: email_input,
            saving: false,
        });
        cx.notify();
    }

    fn save_git(&mut self, cx: &mut Context<Self>) {
        let (Some(api), Some(id)) = (
            self.general.api(),
            self.connections.machines.ready.open.clone(),
        ) else {
            return;
        };
        let Some(edit) = self.connections.machines.ready.git_edit.as_mut() else {
            return;
        };
        let name = edit.name.read(cx).text().trim().to_string();
        let email = edit.email.read(cx).text().trim().to_string();
        if name.is_empty() || email.is_empty() || edit.saving {
            return;
        }
        edit.saving = true;
        cx.notify();
        let api = api.on_machine(&id);
        cx.spawn(async move |this, cx| {
            let saved = cx
                .background_executor()
                .spawn(async move { api.machine_set_git(&name, &email).map(|_| (name, email)) })
                .await;
            let _ = this.update(cx, |settings, cx| {
                match saved {
                    Ok((name, email)) => {
                        settings.connections.machines.ready.git_edit = None;
                        settings.set_prepare_git(&id, GitStep::Copied { name, email });
                    }
                    Err(error) => {
                        if let Some(edit) = settings.connections.machines.ready.git_edit.as_mut() {
                            edit.saving = false;
                        }
                        crate::ui::Toaster::error(heard(&error.to_string()), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The sheet over the page, when open.
    pub(in crate::screens::settings) fn machine_ready_sheet(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let id = self.connections.machines.ready.open.clone()?;
        let list = self.machine_checklist(&id)?;
        let machine = self.machine_display_name(&id);
        let colors = cx.theme().colors.clone();
        let done_tone = StateTone::Done.text(cx.theme());
        let left = list.left();
        let subtitle = match left {
            0 => say("machines.ready.allDone"),
            1 => say("machines.ready.leftOne"),
            n => say_with("machines.ready.leftMany", &[("n", &n)]),
        };
        let fraction = list.done as f32 / list.total.max(1) as f32;
        let close = cx.entity().downgrade();
        let close_x = cx.entity().downgrade();
        let header = div()
            .flex()
            .items_start()
            .gap(px(12.0))
            .px(px(22.0))
            .pt(px(18.0))
            .pb(px(12.0))
            .child(
                div()
                    .flex_none()
                    .size(px(40.0))
                    .rounded(px(11.0))
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.card)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new("server").size(18.0).color(colors.foreground)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(say_with("machines.ready.title", &[("machine", &machine)])),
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
                Button::new("machine-ready-close")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconXs)
                    .on_click(move |_, _, cx| {
                        let _ = close_x.update(cx, |settings, cx| settings.close_ready_sheet(cx));
                    })
                    .child(Icon::new("x").size(14.0)),
            );
        let progress = div()
            .mx(px(22.0))
            .h(px(4.0))
            .rounded(px(2.0))
            .bg(colors.muted)
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .w(gpui::relative(fraction))
                    .rounded(px(2.0))
                    .bg(done_tone),
            );
        let left_column = self.alone_column(&id, &machine, &list, cx);
        let right_column = self.yours_column(&id, &list, cx);
        let pill = say_with(
            "machines.ready.progress",
            &[
                ("machine", &machine),
                ("done", &list.done),
                ("total", &list.total),
            ],
        );
        let footer = div()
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
                    .text_size(px(11.5))
                    .text_color(colors.muted_foreground)
                    .child(say_with("machines.ready.pillHint", &[("pill", &pill)])),
            )
            .child(
                Button::new("machine-ready-use-now")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .text_size(12.5)
                    .on_click(cx.listener(|settings, _, _, cx| settings.close_ready_sheet(cx)))
                    .child(say("machines.ready.useNow")),
            )
            .child(
                Button::new("machine-ready-done")
                    .size(ButtonSize::Sm)
                    .text_size(12.5)
                    .disabled(left > 0)
                    .on_click(cx.listener(|settings, _, _, cx| settings.close_ready_sheet(cx)))
                    .child(say("machines.ready.done")),
            );
        Some(
            Dialog::new("machine-ready", move |_, cx| {
                let _ = close.update(cx, |settings, cx| settings.close_ready_sheet(cx));
            })
            .max_width(760.0)
            .padding(0.0)
            .gap(0.0)
            .close_button(false)
            .child(
                div()
                    .debug_selector(|| "machine-ready".into())
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(progress)
                    .child(
                        div()
                            .flex()
                            .gap(px(26.0))
                            .px(px(22.0))
                            .pt(px(6.0))
                            .pb(px(14.0))
                            .child(left_column)
                            .child(right_column),
                    )
                    .child(footer),
            )
            .into_any_element(),
        )
    }

    fn alone_column(
        &self,
        id: &str,
        machine: &str,
        list: &Checklist,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let machines = &self.connections.machines;
        let version = match machines.reach.get(id) {
            Some(Reach::Online(card)) => card.version.clone(),
            _ => String::new(),
        };
        let service = match self.ssh_address(id) {
            Some(address) => {
                let user = address.split('@').next().unwrap_or_default().to_string();
                say_with("machines.ready.service", &[("user", &user)])
            }
            None => say("machines.ready.relay"),
        };
        let mut rows = vec![item(
            Check::Done,
            say_with("machines.ready.running", &[("version", &version)]),
            service,
            None,
            cx,
        )];
        let installed = &list.alone.installed;
        rows.push(item(
            Check::Done,
            match installed.len() {
                1 => say("machines.ready.agentOne"),
                n => say_with("machines.ready.agentMany", &[("n", &n)]),
            },
            installed.join(", "),
            None,
            cx,
        ));
        for (agent, label) in &list.alone.installing {
            rows.push(item(
                Check::Running(format!("machine-ready-installing-{agent}")),
                say_with("machines.ready.installing", &[("label", &label)]),
                say("machines.ready.officialInstaller"),
                None,
                cx,
            ));
        }
        for (agent, label, why) in &list.alone.failed {
            let (machine_id, agent) = (id.to_string(), agent.clone());
            rows.push(item(
                Check::Todo,
                say_with("machines.ready.notInstalled", &[("label", &label)]),
                why.clone(),
                Some(
                    Button::new(SharedString::from(format!("machine-ready-retry-{agent}")))
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Xs)
                        .text_size(11.5)
                        .on_click(cx.listener(move |settings, _, _, cx| {
                            settings.install_on_machine(&machine_id, &agent, cx)
                        }))
                        .child(say("machines.common.retry"))
                        .into_any_element(),
                ),
                cx,
            ));
        }
        if let Some(programs) = &list.alone.programs {
            rows.push(self.programs_item(id, programs, cx));
        }
        if let Some(audio) = &list.alone.audio {
            rows.push(self.audio_item(id, machine, audio, cx));
        }
        if !list.alone.others.is_empty() {
            let (machine_id, others) = (id.to_string(), list.alone.others.clone());
            rows.push(item(
                Check::Skip,
                say("machines.ready.others"),
                say("machines.ready.othersHint"),
                Some(
                    Button::new("machine-ready-others")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Xs)
                        .text_size(11.5)
                        .on_click(cx.listener(move |settings, _, _, cx| {
                            settings.ask_prepare(
                                &machine_id,
                                others.clone(),
                                None,
                                crate::data::machine_prepare::Extras::default(),
                                cx,
                            )
                        }))
                        .child(say("machines.ready.installToo"))
                        .into_any_element(),
                ),
                cx,
            ));
        }
        let mut from_mac = vec![self.git_item(id, machine, cx)];
        from_mac.extend(self.connectors_item(id, cx));
        div()
            .flex_1()
            .min_w_0()
            .child(heading(
                Some("check"),
                &say_with("machines.ready.alone", &[("machine", &machine)]),
                cx,
            ))
            .children(divided(rows, cx))
            .child(heading(None, &say("machines.ready.fromMac"), cx))
            .children(divided(from_mac, cx))
            .into_any_element()
    }

    /// "Lista de conectores · Slack, Linear · sem os logins": the copy
    /// (`connectors::machine_place`); it leads to Conectores on the machine,
    /// where each one signs in.
    fn connectors_item(&self, id: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let names = self.connectors.place.brought.get(id)?;
        if names.is_empty() {
            return None;
        }
        let colors = cx.theme().colors.clone();
        let machine_id = id.to_string();
        Some(
            div()
                .id("machine-ready-connectors")
                .debug_selector(|| "machine-ready-connectors".into())
                .rounded(px(8.0))
                .cursor_pointer()
                .hover(|row| row.bg(colors.muted.opacity(0.5)))
                .on_click(cx.listener(move |settings, _, _, cx| {
                    settings.close_ready_sheet(cx);
                    cx.emit(super::super::SettingsEvent::ConnectorsOnMachine(
                        machine_id.clone(),
                    ));
                }))
                .child(item(
                    Check::Done,
                    say("machines.ready.connectors"),
                    say_with(
                        "machines.ready.connectorsHint",
                        &[("names", &names.join(", "))],
                    ),
                    None,
                    cx,
                ))
                .into_any_element(),
        )
    }

    fn git_item(&self, id: &str, machine: &str, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        if let Some(edit) = self.connections.machines.ready.git_edit.as_ref() {
            let field = |input: &Entity<TextInput>, selector: &'static str| {
                div()
                    .debug_selector(move || selector.into())
                    .flex()
                    .items_center()
                    .h(px(28.0))
                    .px(px(8.0))
                    .rounded(px(7.0))
                    .border_1()
                    .border_color(colors.input)
                    .bg(colors.background)
                    .text_size(px(12.0))
                    .child(input.clone())
            };
            return div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .py(px(7.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .child(say("machines.ready.gitIdentity")),
                )
                .child(field(&edit.name, "machine-ready-git-name"))
                .child(field(&edit.email, "machine-ready-git-email"))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(6.0))
                        .child(
                            Button::new("machine-ready-git-cancel")
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::Xs)
                                .text_size(11.5)
                                .on_click(cx.listener(|settings, _, _, cx| {
                                    settings.connections.machines.ready.git_edit = None;
                                    cx.notify();
                                }))
                                .child(say("machines.common.cancel")),
                        )
                        .child(
                            Button::new("machine-ready-git-save")
                                .size(ButtonSize::Xs)
                                .text_size(11.5)
                                .disabled(edit.saving)
                                .on_click(cx.listener(|settings, _, _, cx| settings.save_git(cx)))
                                .child(say("machines.common.save")),
                        ),
                )
                .into_any_element();
        }
        let mac = self.connections.machines.prepare.mac_git.clone();
        let (check, detail) = match self.prepare_snapshot(id).git {
            Some(GitStep::Copied { name, .. }) => (
                Check::Done,
                say_with("machines.ready.gitSame", &[("name", &name)]),
            ),
            Some(GitStep::Kept { name, email }) => {
                let same = mac.as_ref().is_some_and(|(n, e)| n == &name && e == &email);
                let detail = if same {
                    say_with("machines.ready.gitSame", &[("name", &name)])
                } else {
                    say_with(
                        "machines.ready.gitKept",
                        &[("name", &name), ("machine", &machine)],
                    )
                };
                (Check::Done, detail)
            }
            Some(GitStep::Failed { message }) => (Check::Todo, message),
            None => (Check::Todo, say("machines.ready.gitNone")),
        };
        item(
            check,
            say("machines.ready.gitIdentity"),
            detail,
            Some(
                Button::new("machine-ready-git-change")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Xs)
                    .text_size(11.5)
                    .on_click(
                        cx.listener(|settings, _, window, cx| settings.start_git_edit(window, cx)),
                    )
                    .child(say("machines.ready.change"))
                    .into_any_element(),
            ),
            cx,
        )
    }

    fn yours_column(&self, id: &str, list: &Checklist, cx: &mut Context<Self>) -> AnyElement {
        let machine = self.machine_display_name(id);
        // The first row waiting on the person gets the strong button.
        let first = list
            .yours
            .iter()
            .position(|row| row.mark == Mark::Todo && row.action.is_some());
        let mut rows: Vec<AnyElement> = list
            .yours
            .iter()
            .enumerate()
            .map(|(at, row)| {
                let button = row.action.map(|action| {
                    let (machine_id, row_owned) = (id.to_string(), row.clone());
                    let label = match action {
                        Action::Install => say("machines.common.install"),
                        Action::SignIn | Action::Terminal => say("machines.common.signIn"),
                    };
                    Button::new(SharedString::from(format!("machine-ready-{}", row.id)))
                        .variant(if Some(at) == first {
                            ButtonVariant::Default
                        } else {
                            ButtonVariant::Outline
                        })
                        .size(ButtonSize::Xs)
                        .text_size(11.5)
                        .on_click(cx.listener(move |settings, _, window, cx| {
                            settings.row_action(&machine_id, &row_owned, window, cx)
                        }))
                        .child(label)
                        .into_any_element()
                });
                provider_item(row, button, cx)
            })
            .collect();
        if let Some(browser) = &list.browser {
            rows.push(self.browser_item(id, &machine, browser, cx));
        }
        let first = list
            .code
            .iter()
            .position(|row| row.action.is_some())
            .filter(|_| first.is_none());
        let code: Vec<AnyElement> = list
            .code
            .iter()
            .enumerate()
            .map(|(at, row)| self.code_row(id, row, Some(at) == first, cx))
            .collect();
        div()
            .flex_1()
            .min_w_0()
            .child(heading(None, &say("machines.ready.onlyYou"), cx))
            .children(divided(rows, cx))
            .when(!code.is_empty(), |column| {
                column
                    .child(heading(None, &say("machines.ready.codeAccounts"), cx))
                    .children(divided(code, cx))
            })
            .into_any_element()
    }
}

pub(super) enum Check {
    Done,
    Todo,
    Skip,
    Running(String),
}

/// `.ck`: green check, dashed amber ring, plain ring, or a spinner.
pub(super) fn check(check: &Check, cx: &gpui::App) -> AnyElement {
    let theme = cx.theme();
    let colors = &theme.colors;
    let base = div()
        .flex_none()
        .size(px(18.0))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center();
    match check {
        Check::Done => {
            let tone = StateTone::Done.text(theme);
            base.bg(tone.opacity(0.16))
                .child(Icon::new("check").size(11.0).stroke(2.4).color(tone))
                .into_any_element()
        }
        Check::Todo => base
            .border_1()
            .border_dashed()
            .border_color(StateTone::NeedsYou.text(theme))
            .into_any_element(),
        Check::Skip => base
            .border_1()
            .border_color(colors.border)
            .into_any_element(),
        Check::Running(id) => base
            .child(spinner(SharedString::from(id.clone()), 12.0))
            .into_any_element(),
    }
}

pub(super) fn texts(title: String, detail: String, dim: bool, cx: &gpui::App) -> gpui::Div {
    let colors = &cx.theme().colors;
    div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .truncate()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .when(dim, |title| title.text_color(colors.muted_foreground))
                .child(title),
        )
        .child(
            div()
                .truncate()
                .text_size(px(11.0))
                .text_color(colors.muted_foreground)
                .child(detail),
        )
}

/// `.it`: a row of the sheet.
pub(super) fn item(
    mark: Check,
    title: String,
    detail: String,
    button: Option<AnyElement>,
    cx: &gpui::App,
) -> AnyElement {
    let dim = matches!(mark, Check::Skip);
    div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .py(px(7.0))
        .min_h(px(41.0))
        .child(check(&mark, cx))
        .child(texts(title, detail, dim, cx))
        .children(button)
        .into_any_element()
}

fn provider_item(row: &Row, button: Option<AnyElement>, cx: &gpui::App) -> AnyElement {
    let mark = match row.mark {
        Mark::Done => Check::Done,
        Mark::Todo => Check::Todo,
        Mark::Skip => Check::Skip,
    };
    let selector = format!("machine-ready-row-{}", row.id);
    div()
        .debug_selector(move || selector.clone())
        .flex()
        .items_center()
        .gap(px(10.0))
        .py(px(7.0))
        .min_h(px(41.0))
        .child(check(&mark, cx))
        .child(super::machine_sign_in::mark_box(&row.id, 28.0, cx))
        .child(texts(row.label.clone(), row.detail.clone(), false, cx))
        .children(button)
        .into_any_element()
}

/// `.stp`: the small capitals over each block ("A VPS fez sozinha" says the
/// machine's own name).
fn heading(icon: Option<&'static str>, text: &str, cx: &gpui::App) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .mt(px(14.0))
        .mb(px(4.0))
        .text_size(px(10.0))
        .text_color(colors.muted_foreground)
        .children(icon.map(|icon| Icon::new(icon).size(11.0).color(colors.muted_foreground)))
        .child(text.to_uppercase())
        .into_any_element()
}

/// Rows with a hairline between them (`.it` and `.it:last-child`).
fn divided(rows: Vec<AnyElement>, cx: &gpui::App) -> Vec<AnyElement> {
    let border = cx.theme().colors.border;
    let count = rows.len();
    rows.into_iter()
        .enumerate()
        .map(|(at, row)| {
            div()
                .when(at + 1 < count, |wrap| wrap.border_b_1())
                .border_color(border)
                .child(row)
                .into_any_element()
        })
        .collect()
}

/// `.ring`: how much is ready, around a hole (16px, 3.3px wide).
fn ring(done: usize, total: usize, cx: &gpui::App) -> AnyElement {
    const SIZE: f32 = 16.0;
    const STROKE: f32 = 3.3;
    let theme = cx.theme();
    let fraction = done as f32 / total.max(1) as f32;
    let (fill, track) = (StateTone::NeedsYou.text(theme), theme.colors.muted);
    let arc = move |bounds: gpui::Bounds<gpui::Pixels>, part: f32, color, window: &mut Window| {
        let part = part.clamp(0.0, 1.0);
        if part <= 0.0 {
            return;
        }
        let center = bounds.center();
        let radius = (SIZE - STROKE) / 2.0;
        let steps = (48.0 * part).ceil().max(2.0) as usize;
        let at = |step: usize| {
            let angle = -std::f32::consts::FRAC_PI_2
                + std::f32::consts::TAU * part * step as f32 / steps as f32;
            gpui::point(
                center.x + px(radius * angle.cos()),
                center.y + px(radius * angle.sin()),
            )
        };
        let mut path = gpui::PathBuilder::stroke(px(STROKE));
        path.move_to(at(0));
        for step in 1..=steps {
            path.line_to(at(step));
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    };
    gpui::canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            arc(bounds, 1.0, track, window);
            arc(bounds, fraction, fill, window);
        },
    )
    .flex_none()
    .size(px(SIZE))
    .into_any_element()
}
