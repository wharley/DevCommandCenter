//! "Sempre ligados" on a machine's page (`docs/mockups/
//! sempre-ligados-na-maquina.html`, local): the tunnels and services that
//! machine keeps up for its tasks, whether each one's port answers, and the
//! one step that puts back what only the person can. `dialog` pastes a
//! command, `output` shows what it printed.

mod dialog;
mod output;

use crate::i18n::{heard, say, say_with};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Context, Entity, FontWeight, Hsla, SharedString, Subscription, Window, div,
    prelude::*, px,
};

use super::super::Settings;
use super::machine_health::THIS_MAC;
use super::machine_sign_in::ForAccount;
use super::view::{card, icon_label};
use crate::data::always_on::{Item, State, lasting};
use crate::data::desktop_api::ApiError;
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, Toaster, spinner};
use dialog::{AlwaysOnDialog, Closed, Focus};
use output::Output;

const EVERY: Duration = Duration::from_secs(5);
/// While one is on its way.
const SOON: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(in crate::screens::settings) struct AlwaysOn {
    /// Each machine's; none for one that did not answer or whose DCC is
    /// older than this.
    read: HashMap<String, Vec<Item>>,
    asked: HashMap<String, Instant>,
    asking: bool,
    /// The item whose button runs.
    acting: Option<String>,
    dialog: Option<(Entity<AlwaysOnDialog>, Subscription)>,
    output: Option<(Entity<Output>, Subscription)>,
}

/// What a row does with its button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    TurnOn,
    TurnOff,
    /// "Cancelar", while the AWS programs are installed.
    Cancel,
    SignIn,
    ChangePort,
    ChangeKey,
}

/// A row's mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Moving,
    On,
    Off,
    NeedsYou,
    Failed,
}

struct Row {
    mark: Mark,
    /// The port in mono before the line, where it is the news.
    address: bool,
    line: String,
    step: Step,
    /// "Ver saída".
    output: bool,
}

fn row(item: &Item, machine: &str, now: i64) -> Row {
    let row = |mark, line: String, step, output| Row {
        mark,
        address: matches!(mark, Mark::On | Mark::Off),
        line,
        step,
        output,
    };
    match &item.state {
        State::Off => row(
            Mark::Off,
            say("machines.alwaysOn.stoppedByYou"),
            Step::TurnOn,
            false,
        ),
        State::Installing => row(
            Mark::Moving,
            say("machines.alwaysOn.installingAws"),
            Step::Cancel,
            false,
        ),
        State::Starting => row(
            Mark::Moving,
            say("machines.alwaysOn.startingShort"),
            Step::TurnOff,
            true,
        ),
        State::Up { since } => row(
            Mark::On,
            say_with("machines.alwaysOn.up", &[("time", &lasting(*since, now))]),
            Step::TurnOff,
            true,
        ),
        State::Retrying { attempt, fell } => row(
            Mark::Moving,
            say_with(
                "machines.alwaysOn.retrying",
                &[
                    (
                        "what",
                        &if *fell {
                            say("machines.alwaysOn.fell")
                        } else {
                            say("machines.alwaysOn.notYet")
                        },
                    ),
                    ("attempt", &attempt),
                ],
            ),
            Step::TurnOff,
            true,
        ),
        State::SignIn { first } => row(
            Mark::NeedsYou,
            if *first {
                say("machines.alwaysOn.awsFirst")
            } else {
                say("machines.alwaysOn.awsExpired")
            },
            Step::SignIn,
            false,
        ),
        State::Key { message } => row(Mark::Failed, heard(message), Step::ChangeKey, true),
        State::PortBusy => row(
            Mark::Failed,
            say_with(
                "machines.alwaysOn.portBusy",
                &[("machine", &machine), ("port", &item.port)],
            ),
            Step::ChangePort,
            false,
        ),
        State::Failed { message } => row(Mark::Failed, heard(message), Step::TurnOn, true),
    }
}

impl Settings {
    /// Each second while the section shows: the machine whose page shows.
    pub(in crate::screens::settings) fn poll_always_on(&mut self, cx: &mut Context<Self>) {
        let Some(machine) = self.shown_health_key().filter(|key| key != THIS_MAC) else {
            return;
        };
        let kept = &self.connections.machines.always_on;
        let moving = kept
            .read
            .get(&machine)
            .is_some_and(|items| items.iter().any(|item| item.state.moving()));
        let every = if moving { SOON } else { EVERY };
        if kept
            .asked
            .get(&machine)
            .is_none_or(|asked| asked.elapsed() >= every)
        {
            self.load_always_on(machine, cx);
        }
    }

    fn load_always_on(&mut self, machine: String, cx: &mut Context<Self>) {
        let Some(api) = self.general.api() else {
            return;
        };
        let kept = &mut self.connections.machines.always_on;
        if kept.asking {
            return;
        }
        kept.asking = true;
        kept.asked.insert(machine.clone(), Instant::now());
        let api = api.on_machine(&machine);
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { api.always_on() })
                .await;
            let _ = this.update(cx, |settings, cx| {
                let kept = &mut settings.connections.machines.always_on;
                kept.asking = false;
                match read {
                    Ok(items) => {
                        kept.read.insert(machine, items);
                    }
                    // Not there: a DCC older than this. A short drop of the
                    // channel keeps what was read.
                    Err(ApiError::Failed(text)) if text == "HTTP 404" => {
                        kept.read.remove(&machine);
                    }
                    Err(_) => {}
                }
                // "respondendo há 2 h" goes on too.
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::screens::settings) fn turn_always_on(
        &mut self,
        machine: String,
        id: String,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(api) = self.general.api() else {
            return;
        };
        if self.connections.machines.always_on.acting.is_some() {
            return;
        }
        self.connections.machines.always_on.acting = Some(id.clone());
        cx.notify();
        let api = api.on_machine(&machine);
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move { api.always_on_turn(&id, on) })
                .await;
            let _ = this.update(cx, |settings, cx| {
                settings.connections.machines.always_on.acting = None;
                match done {
                    Ok(item) => settings.saw_always_on(&machine, item),
                    Err(error) => Toaster::error(heard(&error.to_string()), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// One item as the machine just answered, before the next read.
    fn saw_always_on(&mut self, machine: &str, item: Item) {
        let items = self
            .connections
            .machines
            .always_on
            .read
            .entry(machine.to_string())
            .or_default();
        match items.iter_mut().find(|kept| kept.id == item.id) {
            Some(kept) => *kept = item,
            None => items.push(item),
        }
    }

    /// "+ Adicionar", or an item to change (its name, or the button that
    /// asks for another port or key).
    fn open_always_on(
        &mut self,
        machine: &str,
        item: Option<Item>,
        focus: Focus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(api) = self.general.api() else {
            return;
        };
        let api = api.on_machine(machine);
        let name = self.machine_display_name(machine);
        let dialog = cx.new(|cx| AlwaysOnDialog::new(api, name, item, focus, window, cx));
        let id = machine.to_string();
        let events = cx.subscribe(&dialog, move |settings, _, event: &Closed, cx| {
            settings.connections.machines.always_on.dialog = None;
            match event {
                Closed::Saved(item) => settings.saw_always_on(&id, item.clone()),
                Closed::Removed(gone) => {
                    if let Some(items) = settings.connections.machines.always_on.read.get_mut(&id) {
                        items.retain(|item| &item.id != gone);
                    }
                }
                Closed::Left => {}
            }
            cx.notify();
        });
        self.connections.machines.always_on.dialog = Some((dialog, events));
        cx.notify();
    }

    fn open_always_on_output(&mut self, machine: &str, item: &Item, cx: &mut Context<Self>) {
        let Some(api) = self.general.api() else {
            return;
        };
        let api = api.on_machine(machine);
        let (id, name) = (item.id.clone(), item.name.clone());
        let output = cx.new(|cx| Output::new(api, id, name, cx));
        let events = cx.subscribe(&output, |settings, _, _: &output::Closed, cx| {
            settings.connections.machines.always_on.output = None;
            cx.notify();
        });
        self.connections.machines.always_on.output = Some((output, events));
        cx.notify();
    }

    pub(in crate::screens::settings) fn always_on_dialog(&self) -> Option<AnyElement> {
        let kept = &self.connections.machines.always_on;
        let dialog = kept
            .dialog
            .as_ref()
            .map(|(dialog, _)| dialog.clone().into_any_element());
        dialog.or_else(|| {
            kept.output
                .as_ref()
                .map(|(output, _)| output.clone().into_any_element())
        })
    }

    #[cfg(test)]
    pub(in crate::screens::settings) fn always_on_dialog_for_test(
        &self,
    ) -> Option<Entity<AlwaysOnDialog>> {
        self.connections
            .machines
            .always_on
            .dialog
            .as_ref()
            .map(|(dialog, _)| dialog.clone())
    }

    fn always_on_step(
        &mut self,
        machine: &str,
        item: &Item,
        step: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match step {
            Step::TurnOn => self.turn_always_on(machine.into(), item.id.clone(), true, cx),
            Step::TurnOff | Step::Cancel => {
                self.turn_always_on(machine.into(), item.id.clone(), false, cx)
            }
            Step::SignIn => self.sign_in_on_machine(
                machine,
                "aws",
                "AWS",
                Some(ForAccount::Existing(item.id.clone())),
                window,
                cx,
            ),
            Step::ChangePort => {
                self.open_always_on(machine, Some(item.clone()), Focus::Port, window, cx)
            }
            Step::ChangeKey => {
                self.open_always_on(machine, Some(item.clone()), Focus::Key, window, cx)
            }
        }
    }

    /// The card; none where the machine did not say what it keeps on.
    pub(in crate::screens::settings) fn always_on_card(
        &self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let items = self.connections.machines.always_on.read.get(id)?;
        let colors = cx.theme().colors.clone();
        let machine = self.machine_display_name(id);
        let now = chrono::Utc::now().timestamp();
        let add = {
            let id = id.to_string();
            Button::new("always-on-add")
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .text_size(12.0)
                .on_click(cx.listener(move |settings, _, window, cx| {
                    settings.open_always_on(&id, None, Focus::Command, window, cx)
                }))
                .child(icon_label(
                    Icon::new("plus").size(14.0).into_any_element(),
                    say("machines.alwaysOn.add"),
                ))
        };
        let head = div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .px(px(16.0))
            .py(px(12.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(say("machines.alwaysOn.heading")),
                    )
                    .child(
                        div()
                            .mt(px(2.0))
                            .text_size(px(12.0))
                            .text_color(colors.muted_foreground)
                            .child(say_with(
                                "machines.alwaysOn.headingHint",
                                &[("machine", &machine)],
                            )),
                    ),
            )
            .child(div().flex_none().child(add));
        let rows: Vec<AnyElement> = items
            .iter()
            .map(|item| self.always_on_row(id, &machine, item, now, cx))
            .collect();
        Some(
            card(cx)
                .debug_selector(|| "always-on".into())
                .child(head)
                .children(rows)
                .into_any_element(),
        )
    }

    fn always_on_row(
        &self,
        machine_id: &str,
        machine: &str,
        item: &Item,
        now: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let colors = theme.colors.clone();
        let mono = theme.fonts.mono.clone();
        let short = crate::data::machine_places::short(machine);
        let row = row(item, &short, now);
        let tone: Hsla = match row.mark {
            Mark::NeedsYou => StateTone::NeedsYou.text(theme),
            Mark::Failed => StateTone::Failed.text(theme),
            _ => colors.muted_foreground,
        };
        let dot = |color: Hsla| div().size(px(7.0)).rounded_full().bg(color);
        let mark = match row.mark {
            Mark::Moving => spinner(SharedString::from(format!("always-on-{}", item.id)), 12.0)
                .into_any_element(),
            Mark::On => dot(StateTone::Done.text(theme)).into_any_element(),
            Mark::Off => div()
                .size(px(7.0))
                .rounded_full()
                .border(px(1.5))
                .border_color(colors.muted_foreground)
                .into_any_element(),
            Mark::NeedsYou | Mark::Failed => dot(tone).into_any_element(),
        };
        let acting = self.connections.machines.always_on.acting.as_deref() == Some(&item.id);
        let key = |what: &str| SharedString::from(format!("always-on-{what}-{}", item.id));
        let muted = colors.muted_foreground;
        let output = row.output.then(|| {
            let (machine, item) = (machine_id.to_string(), item.clone());
            Button::new(key("output"))
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .text_size(12.0)
                .text_color(muted)
                .on_click(cx.listener(move |settings, _, _, cx| {
                    settings.open_always_on_output(&machine, &item, cx)
                }))
                .child(say("machines.alwaysOn.seeOutput"))
        });
        let (label, variant) = match row.step {
            Step::TurnOn => (say("machines.alwaysOn.start"), ButtonVariant::Outline),
            Step::TurnOff => (say("machines.common.stop"), ButtonVariant::Outline),
            Step::Cancel => (say("machines.common.cancel"), ButtonVariant::Ghost),
            Step::SignIn => (say("machines.alwaysOn.signInAws"), ButtonVariant::Default),
            Step::ChangePort => (say("machines.alwaysOn.changePort"), ButtonVariant::Outline),
            Step::ChangeKey => (say("machines.alwaysOn.changeKey"), ButtonVariant::Outline),
        };
        let step = {
            let (machine, item, step) = (machine_id.to_string(), item.clone(), row.step);
            Button::new(key("step"))
                .variant(variant)
                .size(ButtonSize::Sm)
                .text_size(12.0)
                .disabled(acting)
                .when(row.step == Step::Cancel, |button| button.text_color(muted))
                .on_click(cx.listener(move |settings, _, window, cx| {
                    settings.always_on_step(&machine, &item, step, window, cx)
                }))
                .child(label)
        };
        let texts = {
            let (machine, changed) = (machine_id.to_string(), item.clone());
            div()
                .id(key("name"))
                .debug_selector({
                    let key = key("name");
                    move || key.to_string()
                })
                .flex_1()
                .min_w_0()
                .cursor_pointer()
                .on_click(cx.listener(move |settings, _, window, cx| {
                    settings.open_always_on(
                        &machine,
                        Some(changed.clone()),
                        Focus::Command,
                        window,
                        cx,
                    )
                }))
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .child(item.name.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .text_size(px(11.5))
                        .text_color(tone)
                        .when(row.address, |line| {
                            line.child(
                                div()
                                    .flex_none()
                                    .font_family(mono)
                                    .child(format!("127.0.0.1:{}", item.port)),
                            )
                            .child(div().flex_none().child("\u{a0}·\u{a0}"))
                        })
                        .child(
                            div()
                                .min_w_0()
                                .when(row.address, |line| line.truncate())
                                .child(row.line),
                        ),
                )
        };
        div()
            .debug_selector({
                let key = key("row");
                move || key.to_string()
            })
            .flex()
            .items_center()
            .gap(px(12.0))
            .px(px(16.0))
            .py(px(11.0))
            .border_t_1()
            .border_color(colors.border.opacity(0.6))
            .child(
                div()
                    .flex_none()
                    .w(px(12.0))
                    .flex()
                    .justify_center()
                    .child(mark),
            )
            .child(texts)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .children(output)
                    .child(step),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(state: State) -> Item {
        Item {
            id: "a".into(),
            name: "Banco de produção".into(),
            command: "x".into(),
            port: 5544,
            access: None,
            state,
        }
    }

    #[test]
    fn each_state_says_what_happens_and_its_one_step() {
        let say = |state| {
            let row = row(&item(state), "VPS", 7200);
            (row.mark, row.line, row.step)
        };
        assert_eq!(
            say(State::Up { since: 0 }),
            (Mark::On, "respondendo há 2 h".into(), Step::TurnOff)
        );
        assert_eq!(
            say(State::Retrying {
                attempt: 2,
                fell: true
            }),
            (
                Mark::Moving,
                "A porta parou de responder · religando, tentativa 2".into(),
                Step::TurnOff
            )
        );
        assert_eq!(
            say(State::PortBusy),
            (
                Mark::Failed,
                "Outro programa da VPS usa a porta 5544.".into(),
                Step::ChangePort
            )
        );
        assert_eq!(say(State::SignIn { first: false }).2, Step::SignIn);
        assert_eq!(say(State::Off).1, "parado por você");
    }
}
