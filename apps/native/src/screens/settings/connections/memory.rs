//! "Memória dos projetos" on a machine's page (`docs/mockups/
//! memoria-na-maquina.html`, local): whether this Mac and the machine know
//! the same of the projects they share, and the switch that stops the
//! exchange. Turning it off erases nothing, so it asks nothing.

use crate::i18n::{heard, say, say_with, spoken};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{AnyElement, Context, FontWeight, Hsla, div, prelude::*, px};

use super::super::Settings;
use super::machine_health::THIS_MAC;
use super::view::card;
use crate::data::always_on::lasting;
use crate::data::desktop_api::ApiError;
use crate::data::machine_memory::Shared;
use crate::data::usage::grouped;
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::{Switch, Toaster, spinner};

const EVERY: Duration = Duration::from_secs(10);
/// While a history is on its way.
const SOON: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(in crate::screens::settings) struct Memories {
    /// Each machine's; none where no memory runs.
    read: HashMap<String, Shared>,
    asked: HashMap<String, Instant>,
    asking: bool,
    /// The machine whose switch was just moved.
    turning: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Moving,
    On,
    Quiet,
    NeedsYou,
}

/// "20 s", "3 min", "2 h": since `since`, in Unix seconds.
fn ago(since: i64, now: i64) -> String {
    match (now - since).max(0) {
        seconds @ 0..60 => format!("{seconds} s"),
        _ => lasting(since, now),
    }
}

fn thousands(count: usize) -> String {
    grouped(count as u64, spoken())
}

fn line(shared: &Shared, machine: &str, now: i64) -> (Mark, String) {
    match shared {
        Shared::Off => (Mark::Quiet, say("machines.memory.off")),
        Shared::Apart => (Mark::Quiet, say("machines.memory.apart")),
        Shared::Away { waiting: 0 } => (
            Mark::Quiet,
            say_with("machines.memory.awayNone", &[("machine", &machine)]),
        ),
        Shared::Away { waiting } => (
            Mark::Quiet,
            say_with(
                if *waiting == 1 {
                    "machines.memory.awayOne"
                } else {
                    "machines.memory.awayMany"
                },
                &[("count", &thousands(*waiting)), ("machine", &machine)],
            ),
        ),
        Shared::Checking => (Mark::Moving, say("machines.common.checking")),
        Shared::Sending {
            project,
            sent,
            total,
        } => (
            Mark::Moving,
            say_with(
                "machines.memory.sending",
                &[
                    ("project", &project),
                    ("sent", &thousands(*sent)),
                    ("total", &thousands(*total)),
                ],
            ),
        ),
        Shared::Receiving { project } => (
            Mark::Moving,
            say_with("machines.memory.receiving", &[("project", &project)]),
        ),
        Shared::Failed { here, last } => {
            let last = last
                .map(|last| say_with("machines.memory.last", &[("ago", &ago(last, now))]))
                .unwrap_or_default();
            (
                Mark::NeedsYou,
                if *here {
                    say_with("machines.memory.failedHere", &[("last", &last)])
                } else {
                    say_with(
                        "machines.memory.failedThere",
                        &[("machine", &machine), ("last", &last)],
                    )
                },
            )
        }
        Shared::Current { projects, checked } => {
            let names = match projects.as_slice() {
                [first, rest @ ..] if !rest.is_empty() => say_with(
                    "machines.memory.andMore",
                    &[("first", &first), ("count", &rest.len())],
                ),
                names => names.join(""),
            };
            (
                Mark::On,
                say_with(
                    "machines.memory.current",
                    &[("names", &names), ("ago", &ago(*checked, now))],
                ),
            )
        }
    }
}

impl Settings {
    /// Each second while the section shows: the machine whose page shows.
    pub(in crate::screens::settings) fn poll_machine_memory(&mut self, cx: &mut Context<Self>) {
        let Some(machine) = self.shown_health_key().filter(|key| key != THIS_MAC) else {
            return;
        };
        let kept = &self.connections.machines.memory;
        let moving = matches!(
            kept.read.get(&machine),
            Some(Shared::Checking | Shared::Sending { .. } | Shared::Receiving { .. })
        );
        let every = if moving { SOON } else { EVERY };
        if kept
            .asked
            .get(&machine)
            .is_none_or(|asked| asked.elapsed() >= every)
        {
            self.load_machine_memory(machine, cx);
        }
    }

    fn load_machine_memory(&mut self, machine: String, cx: &mut Context<Self>) {
        let Some(api) = self.general.api() else {
            return;
        };
        let kept = &mut self.connections.machines.memory;
        if kept.asking || kept.turning.is_some() {
            return;
        }
        kept.asking = true;
        kept.asked.insert(machine.clone(), Instant::now());
        let id = machine.clone();
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { api.machine_memory(&id) })
                .await;
            let _ = this.update(cx, |settings, cx| {
                let kept = &mut settings.connections.machines.memory;
                kept.asking = false;
                // Read before the switch was moved.
                if kept.turning.is_some() {
                    return;
                }
                match read {
                    Ok(shared) => {
                        kept.read.insert(machine, shared);
                    }
                    Err(ApiError::Failed(text)) if text == "HTTP 404" => {
                        kept.read.remove(&machine);
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn share_machine_memory_with(&mut self, machine: String, on: bool, cx: &mut Context<Self>) {
        let Some(api) = self.general.api() else {
            return;
        };
        let kept = &mut self.connections.machines.memory;
        if kept.turning.is_some() {
            return;
        }
        kept.turning = Some(machine.clone());
        // The switch moves at once; the answer says the rest.
        let next = if on { Shared::Checking } else { Shared::Off };
        let before = kept.read.insert(machine.clone(), next);
        cx.notify();
        let id = machine.clone();
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move { api.share_machine_memory(&id, on) })
                .await;
            let _ = this.update(cx, |settings, cx| {
                let kept = &mut settings.connections.machines.memory;
                kept.turning = None;
                match done {
                    Ok(shared) => {
                        kept.read.insert(machine, shared);
                    }
                    Err(error) => {
                        if let Some(before) = before {
                            kept.read.insert(machine, before);
                        }
                        Toaster::error(heard(&error.to_string()), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// One line, between "Sempre ligados" and "Portas das tarefas".
    pub(super) fn memory_card(&self, id: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let kept = &self.connections.machines.memory;
        let shared = kept.read.get(id)?;
        let machine = crate::data::machine_places::short(&self.machine_display_name(id));
        let (mark, line) = line(shared, &machine, chrono::Utc::now().timestamp());
        let theme = cx.theme();
        let colors = theme.colors.clone();
        let tone = match mark {
            Mark::NeedsYou => StateTone::NeedsYou.text(theme),
            _ => colors.muted_foreground,
        };
        let dot = |color: Hsla| div().size(px(7.0)).rounded_full().bg(color);
        let mark = match mark {
            Mark::Moving => spinner("machine-memory-moving", 12.0).into_any_element(),
            Mark::On => dot(StateTone::Done.text(theme)).into_any_element(),
            Mark::Quiet => div()
                .size(px(7.0))
                .rounded_full()
                .border(px(1.5))
                .border_color(colors.muted_foreground)
                .into_any_element(),
            Mark::NeedsYou => dot(tone).into_any_element(),
        };
        let entity = cx.entity().downgrade();
        let turned = id.to_string();
        Some(
            card(cx)
                .debug_selector(|| "machine-memory".into())
                .flex()
                .items_center()
                .gap(px(12.0))
                .px(px(16.0))
                .py(px(11.0))
                .child(
                    div()
                        .flex_none()
                        .w(px(12.0))
                        .flex()
                        .justify_center()
                        .child(mark),
                )
                .child(
                    div()
                        .debug_selector(|| "machine-memory-text".into())
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(colors.foreground)
                                .child(say("machines.memory.title")),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.5))
                                .text_color(tone)
                                .child(line),
                        ),
                )
                .child(
                    div()
                        .debug_selector(|| "machine-memory-switch".into())
                        .flex_none()
                        .child(
                            Switch::new("machine-memory-switch", shared != &Shared::Off)
                                .disabled(kept.turning.as_deref() == Some(id))
                                .on_toggle(move |on, _, cx| {
                                    let _ = entity.update(cx, |settings, cx| {
                                        settings.share_machine_memory_with(turned.clone(), on, cx)
                                    });
                                }),
                        ),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_state_says_what_the_mockup_says() {
        let say = |shared| line(&shared, "VPS", 10_800);
        let current = |projects: &[&str]| Shared::Current {
            projects: projects.iter().map(|name| name.to_string()).collect(),
            checked: 10_780,
        };
        assert_eq!(
            say(current(&["loja"])),
            (
                Mark::On,
                "Em dia com este Mac · loja · conferida há 20 s".into()
            )
        );
        assert_eq!(
            say(current(&["loja", "api", "site", "app"])).1,
            "Em dia com este Mac · loja e mais 3 · conferida há 20 s"
        );
        assert_eq!(
            say(Shared::Sending {
                project: "loja".into(),
                sent: 2100,
                total: 5400
            }),
            (
                Mark::Moving,
                "Enviando o histórico de loja · 2.100 de 5.400 mensagens".into()
            )
        );
        assert_eq!(
            say(Shared::Away { waiting: 12 }),
            (Mark::Quiet, "12 mensagens esperando a VPS voltar".into())
        );
        assert_eq!(
            say(Shared::Away { waiting: 1 }).1,
            "1 mensagem esperando a VPS voltar"
        );
        assert_eq!(
            say(Shared::Failed {
                here: false,
                last: Some(0)
            }),
            (
                Mark::NeedsYou,
                "A memória da VPS não respondeu · última troca há 3 h · tentando de novo".into()
            )
        );
        assert_eq!(
            say(Shared::Failed {
                here: true,
                last: None
            })
            .1,
            "A memória deste Mac não respondeu · tentando de novo"
        );
        assert_eq!(say(Shared::Off).0, Mark::Quiet);
    }
}
