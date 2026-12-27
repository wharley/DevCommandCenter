//! A task at work under the room's conversation, live, as the mockup's
//! work card: the agent's face at work, the task, "trabalhando", what it
//! does now on the shared pulse ("Editando checkout.tsx", "Pensando…") with
//! the time since its turn started and the steps so far, and a foot with
//! the task's project, "Parar" and "Abrir". The row follows only the task's own
//! conversation (the one the agent opened, or the one an agent works in),
//! read for its open turn by the room's live loop (`room_live_poll`); its
//! answer comes later, in the result card. Once that turn ends the row
//! leaves.

use gpui::{AnyElement, App, Context, SharedString, div, prelude::*, px};

use super::room::TeamRoom;
use super::room_family::{Tone, Work, chip, work_card};
use super::room_live_text::clock_text;
use super::room_live_turn::shimmer;
use crate::agent::{Mood, MoodAvatarView};
use crate::data::agents::AgentRecord;
use crate::data::team_room::HomeFeed;
use crate::data::team_room_poll::LiveProbe;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant};

/// One task row to draw.
pub(super) struct TaskRun<'a> {
    /// Names the row for tests ("room-running-0").
    pub key: String,
    pub agent: &'a AgentRecord,
    pub task_name: String,
    pub task_id: String,
    /// The conversation followed, once known.
    pub session_id: Option<String>,
    /// When the task's turn started, as the sidebar read it: the clock's
    /// start until the turn itself is read.
    pub started_at: Option<String>,
    /// A trigger's chip ("Gatilho · CI falhou").
    pub chip: Option<SharedString>,
}

impl TeamRoom {
    /// The conversations the task rows follow, with their agent: each
    /// running task's own and each agent's at work in a task here.
    pub(super) fn followed_tasks(&self, cx: &App) -> Vec<(String, String)> {
        self.running_here(cx)
            .into_iter()
            .filter_map(|task| Some((task.agent_id, task.task_session_id?)))
            .chain(
                self.at_work_here(cx)
                    .into_iter()
                    .map(|work| (work.agent_id, work.session_id)),
            )
            .collect()
    }

    /// What this beat reads for the task rows: what is no longer followed
    /// is dropped, what is new starts from its first event.
    pub(super) fn task_probes(&mut self, cx: &App) -> Vec<LiveProbe> {
        let followed = self.followed_tasks(cx);
        self.live.tasks.retain(|feed| {
            followed
                .iter()
                .any(|(_, session)| *session == feed.session_id)
        });
        for (agent, session) in &followed {
            if !self
                .live
                .tasks
                .iter()
                .any(|feed| feed.session_id == *session)
            {
                self.live.tasks.push(HomeFeed::new(agent, session));
            }
        }
        self.live.tasks.iter().map(HomeFeed::turn_probe).collect()
    }

    /// The row, or none once its turn was read ended.
    pub(super) fn task_row(
        &self,
        run: TaskRun,
        open: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let colors = cx.theme().colors.clone();
        let feed = run.session_id.as_deref().and_then(|session| {
            self.live
                .tasks
                .iter()
                .find(|feed| feed.session_id == session && feed.last_sequence() > 0)
        });
        let turn = match feed {
            Some(feed) => Some(feed.now.live()?.clone()),
            None => None,
        };
        let started = turn
            .as_ref()
            .and_then(|turn| turn.started_at.as_deref())
            .or(run.started_at.as_deref())
            .and_then(crate::data::time::parse_ms);
        let seconds = started.map_or(0, |started| (wall_ms(cx) - started) / 1000);
        let clock = clock_text(seconds);
        let label = turn
            .as_ref()
            .map(|turn| self.doing_label(turn, seconds, cx));
        #[cfg(test)]
        self.live.drawn.borrow_mut().insert(
            run.key.clone(),
            (
                clock.clone(),
                label
                    .as_ref()
                    .map(|label| label.to_string())
                    .unwrap_or_default(),
            ),
        );
        let key = run.key;
        let steps_done = turn.as_ref().map_or(0, |turn| turn.steps.len());
        let mut live = vec![
            div()
                .debug_selector({
                    let key = format!("{key}-clock");
                    move || key.clone()
                })
                .flex_none()
                .text_color(colors.muted_foreground)
                .child(match steps_done {
                    0 => format!("· {clock}"),
                    count => format!(
                        "· {clock} · {}",
                        cx.t_with("agents.room.task.steps", &Args::count(count as i64))
                    ),
                })
                .into_any_element(),
        ];
        if let Some(label) = label {
            live.insert(
                0,
                shimmer(format!("{key}-doing"), label, colors.foreground).into_any_element(),
            );
        }
        let project = self.project_name(&run.task_id, cx);
        let machine = self.task_machine(&run.task_id, &project, cx);
        let elsewhere = machine.is_some();
        let (sub, mut place) = match machine {
            Some((line, foot)) => (Some(line), foot),
            None => (None, super::room_family::place_text(&project, cx)),
        };
        if let Some(chip) = run.chip {
            place = format!("{chip} · {place}").into();
        }
        let mut actions = Vec::new();
        if let Some(session) = run.session_id.clone() {
            let stopping = self.live.stopping.contains(&session);
            let stop_key = format!("{key}-stop");
            actions.push(
                div()
                    .debug_selector(move || stop_key.clone())
                    .child(
                        Button::new(SharedString::from(format!("{key}-stop-button")))
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Xs)
                            .disabled(stopping)
                            .on_click(cx.listener(move |room, _, _, cx| {
                                cx.stop_propagation();
                                room.stop_turn(session.clone(), cx)
                            }))
                            .child(cx.t(if stopping {
                                "agents.room.live.stopping"
                            } else {
                                "agents.room.live.stop"
                            })),
                    )
                    .into_any_element(),
            );
        }
        let open_key = format!("{key}-open");
        actions.push(
            div()
                .debug_selector(move || open_key.clone())
                .child(
                    Button::new(SharedString::from(format!("{key}-open-button")))
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Xs)
                        .child(cx.t(if elsewhere {
                            "agents.room.task.openTask"
                        } else {
                            "agents.room.task.open"
                        })),
                )
                .into_any_element(),
        );
        let card = work_card(
            Work {
                id: SharedString::from(key.clone()),
                face: MoodAvatarView::new(
                    SharedString::from(format!("{key}-face")),
                    &run.agent.avatar,
                    Mood::Working,
                    24.0,
                )
                .into_any_element(),
                title: run.task_name.into(),
                sub,
                chip: Some(chip(cx.t("agents.room.task.working"), Tone::Run, cx)),
                body: vec![
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .min_w_0()
                        .child(
                            div()
                                .flex_none()
                                .size(px(7.0))
                                .rounded_full()
                                .bg(Tone::Run.color(cx)),
                        )
                        .children(live)
                        .into_any_element(),
                ],
                place,
                actions,
                open: None,
            },
            cx,
        );
        Some(
            card.cursor_pointer()
                .hover(|card| card.border_color(colors.ring))
                .on_click(cx.listener(move |room, _, _, cx| open(room, cx)))
                .into_any_element(),
        )
    }
}

/// The wall clock the task clocks read. Under test it moves with the
/// executor's clock, so a test can advance it.
fn wall_ms(cx: &App) -> i64 {
    #[cfg(test)]
    {
        use std::cell::Cell;
        use std::time::Instant;
        thread_local! {
            static ANCHOR: Cell<Option<(Instant, i64)>> = const { Cell::new(None) };
        }
        let now = cx.background_executor().now();
        let (at, ms) = ANCHOR.with(|anchor| {
            let set = anchor
                .get()
                .unwrap_or((now, chrono::Utc::now().timestamp_millis()));
            anchor.set(Some(set));
            set
        });
        return ms + now.saturating_duration_since(at).as_millis() as i64;
    }
    #[cfg(not(test))]
    {
        let _ = cx;
        chrono::Utc::now().timestamp_millis()
    }
}
