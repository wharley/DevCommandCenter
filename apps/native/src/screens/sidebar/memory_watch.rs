//! "{máquina} está com pouca memória" at the rail's foot (T3; mockup E1,
//! screen 7): this Mac and each connected machine are asked their health
//! every 30 s while the app is in front; one pressed for memory lights an
//! amber icon (the list does not move), whose card names the tasks eating
//! the most, with "Parar", and hides until it passes, for an hour or until
//! tomorrow.

use std::collections::HashMap;

use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::Sidebar;
use crate::data::desktop_api::DesktopApi;
use crate::data::machine_health::{Level, MachineHealth, TaskUse, size};
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::popover::{Popover, PopoverAlign, PopoverSide};
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, Toaster};

const EVERY_MS: i64 = 30_000;
const HOUR_MS: i64 = 60 * 60 * 1000;
const SHOWN_TASKS: usize = 3;
/// This computer's key.
const THIS_MAC: &str = "this-mac";

/// A machine short of memory.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Pressed {
    pub key: String,
    pub name: String,
    pub health: MachineHealth,
}

/// How long the person hid a machine's warning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hidden {
    /// Until the machine is fine again.
    UntilFine,
    Until(i64),
}

#[derive(Default)]
pub(super) struct MemoryWatch {
    pub(super) pressed: Vec<Pressed>,
    pub(super) hidden: HashMap<String, Hidden>,
    pub(super) open: bool,
    read_at_ms: i64,
    reading: bool,
    stopping: Option<String>,
    /// The machine names last drawn (`machine_places::generation`).
    pub(super) places_seen: u64,
}

impl MemoryWatch {
    /// The machines to read even with the app behind: not read since it
    /// opened, or one did not answer (their rows show its name and state).
    pub(super) fn read_behind(&self) -> bool {
        !crate::data::machine_places::read_once() || crate::data::machine_places::any_silent()
    }

    /// The warnings to show at `now`.
    pub(super) fn shown(&self, now: i64) -> Vec<&Pressed> {
        self.pressed
            .iter()
            .filter(|pressed| match self.hidden.get(&pressed.key) {
                None => true,
                Some(Hidden::UntilFine) => false,
                Some(Hidden::Until(at)) => now >= *at,
            })
            .collect()
    }

    /// A new read: machines fine again forget "até resolver".
    pub(super) fn take(&mut self, pressed: Vec<Pressed>) {
        self.hidden.retain(|key, hidden| {
            *hidden != Hidden::UntilFine || pressed.iter().any(|p| &p.key == key)
        });
        self.pressed = pressed;
        if self.pressed.is_empty() {
            self.open = false;
        }
    }
}

/// The machines' health, those pressed for memory kept.
fn read_pressed(api: &DesktopApi) -> Vec<Pressed> {
    let mut asked = vec![(THIS_MAC.to_string(), "Este Mac".to_string(), api.clone())];
    if let Ok(list) = api.machine_list() {
        asked.extend(
            list.machines
                .into_iter()
                .filter(|machine| machine.connected)
                .map(|machine| {
                    (
                        machine.id.clone(),
                        machine.name,
                        api.on_machine(&machine.id),
                    )
                }),
        );
    }
    asked
        .into_iter()
        .filter_map(|(key, name, api)| {
            let health = api.machine_health().ok()?;
            (health.memory_level != Level::None).then_some(Pressed { key, name, health })
        })
        .collect()
}

impl Sidebar {
    pub(super) fn refresh_memory_watch(&mut self, now: i64, cx: &mut Context<Self>) {
        let watch = &mut self.memory_watch;
        // Until the machines are read (the server still starting), soon again.
        let every = if crate::data::machine_places::read_once() {
            EVERY_MS
        } else {
            3_000
        };
        if cfg!(test) || watch.reading || now - watch.read_at_ms < every {
            return;
        }
        let Some(api) = DesktopApi::load() else {
            return;
        };
        watch.read_at_ms = now;
        watch.reading = true;
        cx.spawn(async move |this, cx| {
            let pressed = cx
                .background_executor()
                .spawn(async move { read_pressed(&api) })
                .await;
            let _ = this.update(cx, |sidebar, cx| {
                sidebar.memory_watch.reading = false;
                // The same read names the machines the rows show.
                let places = crate::data::machine_places::generation();
                if sidebar.memory_watch.places_seen != places {
                    sidebar.memory_watch.places_seen = places;
                    cx.notify();
                }
                if sidebar.memory_watch.pressed != pressed {
                    sidebar.memory_watch.take(pressed);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn hide_memory(&mut self, key: String, hidden: Hidden, cx: &mut Context<Self>) {
        self.memory_watch.hidden.insert(key, hidden);
        if self
            .memory_watch
            .shown(crate::data::time::now_ms())
            .is_empty()
        {
            self.memory_watch.open = false;
        }
        cx.notify();
    }

    fn stop_heavy_task(&mut self, key: String, task: TaskUse, cx: &mut Context<Self>) {
        let Some(api) = DesktopApi::load() else {
            return;
        };
        let api = if key == THIS_MAC {
            api
        } else {
            api.on_machine(&key)
        };
        self.memory_watch.stopping = Some(task.workspace_id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let title = task.title.clone();
            let done = cx
                .background_executor()
                .spawn(async move {
                    if task.running
                        && let Some(session) = &task.session_id
                    {
                        let _ = api.abort(session);
                    }
                    api.stop_task_processes(&task.workspace_id)
                })
                .await;
            let _ = this.update(cx, |sidebar, cx| {
                sidebar.memory_watch.stopping = None;
                // Read again soon: what was stopped frees its memory.
                sidebar.memory_watch.read_at_ms = 0;
                match done {
                    Ok(_) => Toaster::success(format!("{title} parada"), cx),
                    Err(error) => Toaster::error(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// The amber icon and its card, when a machine is short of memory.
pub(super) fn render(sidebar: &Sidebar, cx: &mut Context<Sidebar>) -> Option<AnyElement> {
    let now = crate::data::time::now_ms();
    if sidebar.memory_watch.shown(now).is_empty() {
        return None;
    }
    let amber = StateTone::NeedsYou.text(cx.theme());
    let trigger = Button::new("memory-pressure")
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::Icon)
        .child(Icon::new("triangle-alert").stroke(1.85).color(amber));
    let entity = cx.entity().downgrade();
    let content_entity = entity.clone();
    Some(
        Popover::new(
            "memory-pressure-card",
            sidebar.memory_watch.open,
            trigger,
            move |_, cx| {
                content_entity
                    .update(cx, |sidebar, cx| card(sidebar, cx))
                    .unwrap_or_else(|_| div().into_any_element())
            },
            move |open, _, cx| {
                let _ = entity.update(cx, |sidebar, cx| {
                    sidebar.memory_watch.open = open;
                    cx.notify();
                });
            },
        )
        .side(PopoverSide::Top)
        .align(PopoverAlign::Start)
        .side_offset(8.0)
        .width(320.0)
        .into_any_element(),
    )
}

fn card(sidebar: &Sidebar, cx: &mut Context<Sidebar>) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let amber = StateTone::NeedsYou.text(cx.theme());
    let now = crate::data::time::now_ms();
    let stopping = sidebar.memory_watch.stopping.clone();
    let machines: Vec<AnyElement> = sidebar
        .memory_watch
        .shown(now)
        .into_iter()
        .map(|pressed| {
            let tasks: Vec<AnyElement> = pressed
                .health
                .tasks
                .iter()
                .take(SHOWN_TASKS)
                .map(|task| {
                    let (key, target) = (pressed.key.clone(), task.clone());
                    let detail = if task.heaviest.is_empty() {
                        String::new()
                    } else {
                        format!(" · {}", task.heaviest)
                    };
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .py(px(4.0))
                        .text_size(px(12.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(colors.foreground)
                                .child(format!("{}{detail}", task.title)),
                        )
                        .child(
                            div()
                                .font_family(cx.theme().fonts.mono.clone())
                                .text_color(colors.muted_foreground)
                                .child(size(task.memory_bytes)),
                        )
                        .child(
                            Button::new(SharedString::from(format!(
                                "memory-stop-{}",
                                task.workspace_id
                            )))
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Xs)
                            .text_size(11.5)
                            .disabled(stopping.is_some())
                            .on_click(cx.listener(move |sidebar, _, _, cx| {
                                sidebar.stop_heavy_task(key.clone(), target.clone(), cx)
                            }))
                            .child("Parar"),
                        )
                        .into_any_element()
                })
                .collect();
            let hide =
                |label: &'static str, id: &str, hidden: Hidden, cx: &mut Context<Sidebar>| {
                    let key = pressed.key.clone();
                    div()
                        .id(SharedString::from(format!(
                            "memory-hide-{id}-{}",
                            pressed.key
                        )))
                        .cursor_pointer()
                        .underline()
                        .on_click(cx.listener(move |sidebar, _, _, cx| {
                            sidebar.hide_memory(key.clone(), hidden, cx)
                        }))
                        .child(label)
                };
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(Icon::new("triangle-alert").size(13.0).color(amber))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(colors.foreground)
                                .child(format!("{} está com pouca memória", pressed.name)),
                        ),
                )
                .child(
                    div()
                        .mb(px(4.0))
                        .text_size(px(11.5))
                        .text_color(colors.muted_foreground)
                        .child(
                            "Os agentes esperam e podem cair. Parar a tarefa maior ajuda as \
                             outras.",
                        ),
                )
                .children(tasks)
                .child(
                    div()
                        .mt(px(6.0))
                        .flex()
                        .gap(px(10.0))
                        .text_size(px(11.0))
                        .text_color(colors.muted_foreground)
                        .child("Ocultar:")
                        .child(hide("até resolver", "fine", Hidden::UntilFine, cx))
                        .child(hide("1 hora", "hour", Hidden::Until(now + HOUR_MS), cx))
                        .child(hide("até amanhã", "day", Hidden::Until(tomorrow(now)), cx)),
                )
                .into_any_element()
        })
        .collect();
    div()
        .debug_selector(|| "memory-pressure-card".into())
        .p(px(4.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .children(machines)
        .into_any_element()
}

/// The next local midnight after `now`.
fn tomorrow(now: i64) -> i64 {
    use chrono::{Local, TimeZone};
    let today = Local
        .timestamp_millis_opt(now)
        .single()
        .map(|at| at.date_naive())
        .unwrap_or_default();
    today
        .succ_opt()
        .and_then(|day| day.and_hms_opt(0, 0, 0))
        .and_then(|midnight| Local.from_local_datetime(&midnight).single())
        .map_or(now + 24 * HOUR_MS, |midnight| midnight.timestamp_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pressed(key: &str) -> Pressed {
        Pressed {
            key: key.into(),
            name: key.into(),
            health: MachineHealth::default(),
        }
    }

    #[test]
    fn a_hidden_warning_returns_when_its_time_ends_or_the_machine_recovers() {
        let mut watch = MemoryWatch::default();
        watch.take(vec![pressed("vps"), pressed("this-mac")]);
        assert_eq!(watch.shown(0).len(), 2);
        watch.hidden.insert("vps".into(), Hidden::Until(100));
        watch.hidden.insert("this-mac".into(), Hidden::UntilFine);
        assert!(watch.shown(50).is_empty());
        // The hour is over.
        assert_eq!(watch.shown(150).len(), 1);
        // This Mac recovered, then ran short again: it warns again.
        watch.take(vec![pressed("vps")]);
        watch.take(vec![pressed("vps"), pressed("this-mac")]);
        assert!(watch.shown(150).iter().any(|p| p.key == "this-mac"));
    }

    #[test]
    fn tomorrow_is_after_now_and_within_a_day() {
        let now = 1_765_000_000_000;
        let at = tomorrow(now);
        assert!(at > now && at <= now + 24 * HOUR_MS);
    }
}
