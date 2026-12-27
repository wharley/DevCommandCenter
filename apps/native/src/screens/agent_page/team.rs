//! The team's screen ("Agentes" in the sidebar): the agents down the left,
//! the Coordinator on top and then who needs the person (`team_order`),
//! each with its mascot as it is and its mood, and "Novo agente"; in the
//! center the Coordinator's conversation (the room on the whole team,
//! `room`) or the page of the agent picked.

use gpui::{
    AnyElement, AppContext, Context, IntoElement, Render, SharedString, Window, div, prelude::*, px,
};

use super::agent_card::card_trigger;
use super::team_computers::{DIMMED, machine_args};
use super::team_order::{Place, arrange};
use super::team_state::{TeamFacts, Tone, state_line};
use super::{AgentPage, AgentPageEvent, room};
use crate::agent::{Mood, MoodAvatarView};
use crate::data::agents::AgentState;
use crate::data::machine_care::reachable;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::Icon;
use dcc_core::domain::agent_guide::GUIDE_PRESET;

/// The column's width.
const TEAM_WIDTH: f32 = 224.0;

impl AgentPage {
    /// The team room, with `draft` in its field when given.
    pub fn open_room(&mut self, draft: Option<String>, cx: &mut Context<Self>) {
        self.room_open = true;
        self.editor = None;
        self.room_draft = draft;
        // The limit may have changed in Settings meanwhile.
        if let Some((room, _)) = &self.room {
            room.update(cx, |room, cx| {
                room.reload_cleanup();
                room.read_limits(cx);
            });
        }
        cx.notify();
    }

    /// The room, on the whole team or on one agent (`focus`).
    pub(super) fn room_element(
        &mut self,
        focus: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let room = match &self.room {
            Some((room, _)) => room.clone(),
            None => {
                let (sidebar, composer) = (self.sidebar.clone(), self.composer.clone());
                let place = self.place.clone();
                let room = cx.new(|cx| room::TeamRoom::new(place, sidebar, composer, window, cx));
                let events =
                    cx.subscribe_in(&room, window, |page, _, event, window, cx| match event {
                        room::RoomEvent::OpenSession {
                            task_id,
                            session_id,
                        } => cx.emit(AgentPageEvent::OpenSession {
                            task_id: task_id.clone(),
                            session_id: session_id.clone(),
                        }),
                        room::RoomEvent::OpenPullRequest(pr_id) => {
                            cx.emit(AgentPageEvent::OpenPullRequest(pr_id.clone()))
                        }
                        room::RoomEvent::OpenTask(task_id) => {
                            cx.emit(AgentPageEvent::OpenTask(task_id.clone()))
                        }
                        room::RoomEvent::OpenTaskChanges(task_id) => {
                            cx.emit(AgentPageEvent::OpenTaskChanges(task_id.clone()))
                        }
                        room::RoomEvent::DeliverTask { task_id, step } => {
                            cx.emit(AgentPageEvent::DeliverTask {
                                task_id: task_id.clone(),
                                step: *step,
                            })
                        }
                        room::RoomEvent::OpenAgent(agent_id) => {
                            page.show_info(agent_id.clone(), cx)
                        }
                        room::RoomEvent::OpenMachines => cx.emit(AgentPageEvent::OpenMachines),
                        room::RoomEvent::ToggleInfo => page.toggle_info(cx),
                        room::RoomEvent::OpenAgentConversation(agent_id) => {
                            page.show_conversation(agent_id.clone(), cx)
                        }
                        room::RoomEvent::AgentCreated {
                            agent_id,
                            first_request,
                        } => {
                            if !cfg!(test) {
                                page.sidebar
                                    .update(cx, |sidebar, cx| sidebar.reload_now(cx));
                            }
                            page.show_conversation(agent_id.clone(), cx);
                            page.room_draft = Some(first_request.clone());
                        }
                        room::RoomEvent::EditProposal(proposal) => {
                            page.edit_proposal(proposal.clone(), window, cx)
                        }
                        room::RoomEvent::EditDraft(record) => page.edit(record.clone(), window, cx),
                    });
                self.room = Some((room.clone(), events));
                room
            }
        };
        let info_open = self.info.open;
        room.update(cx, |room, cx| {
            room.info_open = info_open;
            room.set_focus(focus, cx)
        });
        if let Some(query) = self.room_find.take() {
            room.update(cx, |room, cx| room.open_find_on(&query, window, cx));
        }
        if let Some(draft) = self.room_draft.take() {
            let input = room.read(cx).input.clone();
            input.update(cx, |area, cx| area.set_text(&draft, cx));
            let handle = gpui::Focusable::focus_handle(input.read(cx), cx);
            window.focus(&handle, cx);
        }
        room.into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn team_row(
        &self,
        index: usize,
        id: String,
        name: String,
        avatar: &dcc_core::domain::agent::AgentAvatar,
        mood: Mood,
        line: (SharedString, Tone),
        coordinator: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let agent_id = id.clone();
        // The Coordinator's row is its conversation, the room on the team.
        let current = if coordinator {
            self.room_open && self.editor.is_none()
        } else {
            !self.room_open && self.agent_id == id && self.editor_is_for_agent(cx)
        };
        let (line, tone) = line;
        // Waiting on the person, the whole row shows what it needs
        // (`agent_card_needs`); else the face shows who it is.
        let needs = !coordinator && mood == Mood::NeedsYou;
        let face = div()
            .debug_selector(move || format!("team-face-{index}"))
            .child(MoodAvatarView::new(
                SharedString::from(format!("team-face-{index}")),
                avatar,
                mood,
                30.0,
            ));
        let face = if needs {
            face.into_any_element()
        } else {
            card_trigger(
                self,
                format!("team-face-{index}"),
                &agent_id,
                true,
                face,
                window,
                cx,
            )
        };
        let row = div()
            .id(SharedString::from(format!("team-agent-{index}")))
            .debug_selector(move || format!("team-agent-{index}"))
            .flex()
            .items_center()
            .gap(px(10.0))
            .px(px(8.0))
            .py(px(6.0))
            .rounded(cx.theme().radius.control)
            .cursor_pointer()
            .when(current, |row| row.bg(colors.accent))
            .when(!current, |row| {
                row.hover(move |style| style.bg(colors.accent.opacity(0.5)))
            })
            .on_click(cx.listener(move |page, _, _, cx| {
                if coordinator {
                    page.open_room(None, cx);
                } else {
                    page.show_conversation(id.clone(), cx);
                }
            }))
            // On the room's clock: the column's bob and the room's land in
            // one frame.
            .child(face)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(colors.foreground)
                            .child(name),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.0))
                            .text_color(match tone {
                                Tone::Urgent => crate::theme::tailwind::AMBER_600.hsla(),
                                Tone::Active => crate::theme::tailwind::GREEN_600.hsla(),
                                Tone::Quiet => colors.muted_foreground,
                            })
                            .child(line),
                    ),
            );
        let row = if needs {
            card_trigger(
                self,
                format!("team-row-{index}"),
                &agent_id,
                false,
                row,
                window,
                cx,
            )
        } else {
            row.into_any_element()
        };
        // Its menu on a right click (`team_menu`).
        self.with_agent_menu(index, &agent_id, coordinator, row, cx)
    }

    /// The agent picked is shown (not "Novo agente" in the editor).
    pub(super) fn editor_is_for_agent(&self, cx: &gpui::App) -> bool {
        self.editor
            .as_ref()
            .is_none_or(|(editor, _)| !editor.read(cx).is_new())
    }

    fn team_column(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let sidebar = self.sidebar.read(cx);
        let facts = TeamFacts::read(sidebar);
        // Paused, who only watched sleeps and says so (Synara's paused
        // mate); work already going keeps its own line.
        let here = self.place.is_none();
        let paused = super::team_foot::paused_on(self.place.as_deref(), cx);
        let agents: Vec<_> = self
            .team(cx)
            .iter()
            .map(|agent| {
                let mood = sidebar
                    .mood(&agent.id, cx)
                    .unwrap_or_else(|| Mood::of(AgentState::Idle, false, false));
                let resting = paused && matches!(mood, Mood::Asleep | Mood::Watching | Mood::Done);
                let mood = if resting { Mood::Asleep } else { mood };
                let line = if resting {
                    (cx.t("agents.team.paused"), Tone::Quiet)
                } else {
                    state_line(agent, mood, &facts, cx)
                };
                let coordinator = agent.preset.as_deref() == Some(GUIDE_PRESET);
                (
                    agent.id.clone(),
                    agent.name.clone(),
                    agent.avatar.clone(),
                    mood,
                    line,
                    coordinator,
                )
            })
            .collect();
        let order = arrange(
            &agents
                .iter()
                .map(|agent| (agent.5, agent.3))
                .collect::<Vec<_>>(),
        );
        let waiting = order
            .iter()
            .filter(|(_, place)| *place == Place::NeedsYou)
            .count();
        let group = |text: SharedString, attention: bool| {
            div()
                .px(px(8.0))
                .pt(px(14.0))
                .pb(px(4.0))
                .text_size(px(11.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(if attention {
                    crate::theme::tailwind::AMBER_600.hsla()
                } else {
                    colors.muted_foreground
                })
                .child(text)
                .into_any_element()
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut last: Option<Place> = None;
        for (index, place) in order {
            if last != Some(place) {
                match place {
                    Place::Coordinator => {}
                    Place::NeedsYou => rows.push(group(
                        cx.t_with(
                            "agents.team.needsYou",
                            &Args::default().with("count", waiting.to_string()),
                        ),
                        true,
                    )),
                    Place::Team => rows.push(group(cx.t("agents.team.title"), false)),
                }
                last = Some(place);
            }
            let (id, name, avatar, mood, line, coordinator) = agents[index].clone();
            rows.push(self.team_row(
                index,
                id,
                name,
                &avatar,
                mood,
                line,
                coordinator,
                window,
                cx,
            ));
        }
        let creating = !self.editor_is_for_agent(cx);
        let there = self.machine(cx).map(|team| team.name.clone());
        let away = self
            .machine(cx)
            .is_some_and(|team| team.reach == crate::data::machine_lists::Reach::Away);
        let new_agent = div()
            .id("team-new-agent")
            .debug_selector(|| "team-new-agent".into())
            .flex()
            .items_center()
            .gap(px(10.0))
            .px(px(8.0))
            .h(px(34.0))
            .rounded(cx.theme().radius.control)
            .text_size(px(13.0))
            .text_color(colors.muted_foreground)
            .when(away, |row| row.opacity(DIMMED))
            .when(creating, |row| {
                row.bg(colors.accent).text_color(colors.foreground)
            })
            .when(!creating && !away, |row| {
                row.hover(move |style| {
                    style
                        .bg(colors.accent.opacity(0.5))
                        .text_color(colors.foreground)
                })
            })
            .when(!away, |row| {
                row.cursor_pointer()
                    .on_click(cx.listener(|page, _, window, cx| page.open_new_agent(window, cx)))
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .size(px(30.0))
                    .items_center()
                    .justify_center()
                    .child(Icon::new("plus").size(16.0)),
            )
            .child(div().min_w_0().truncate().child(if let Some(name) = there {
                cx.t_with("agents.computers.newOn", &machine_args(&name))
            } else if self.sidebar.read(cx).machine_teams().is_empty() {
                cx.t("agents.team.new")
            } else if cfg!(target_os = "macos") {
                cx.t("agents.computers.newHere")
            } else {
                cx.t("agents.computers.newHereOther")
            }));
        // A machine whose team cannot be looked after from here gets none.
        let last = reachable(self.place.as_deref(), cx).then(|| {
            match self.empty_team_card(cx).filter(|_| here) {
                Some(card) => card,
                None => new_agent.into_any_element(),
            }
        });
        let pills = self.computer_pills(cx);
        let note = self.computer_note(cx);
        div()
            .id("team-column")
            .debug_selector(|| "team-column".into())
            .flex()
            .flex_col()
            .flex_none()
            .w(px(TEAM_WIDTH))
            .h_full()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(2.0))
            .px(px(8.0))
            .pt(px(16.0))
            .pb(px(10.0))
            .border_r_1()
            .border_color(colors.border.opacity(0.7))
            .children(pills)
            .children(note)
            .child(
                div()
                    .debug_selector(|| "team-rows".into())
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .when(away, |rows| rows.opacity(super::team_computers::DIMMED))
                    .children(rows),
            )
            .children(last)
            .child(div().flex_1())
            .child(self.team_foot(cx))
            .into_any_element()
    }
}

impl Render for AgentPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = self.page_body(window, cx);
        let hello = self.hello_sheet(window, cx);
        let stop_all = self.stop_all_dialog(cx);
        let sheet = self.agent_sheet(window, cx);
        div()
            .relative()
            .flex()
            .size_full()
            .min_h_0()
            .bg(cx.theme().colors.background)
            .child(self.team_column(window, cx))
            .child(div().flex_1().min_w_0().h_full().child(body))
            .children(hello)
            .children(stop_all)
            .children(sheet)
    }
}
