//! A DCC agent's page (`AgentPage`), in the center: its mascot, state and
//! what it runs on; how it is called; its conversations in every project
//! (opening one goes to that task); the person's extra instructions; and
//! its role, folded. It reads the sidebar, which reads the agents every few
//! seconds; "Editar" changes what the person owns.

use gpui::{
    AnyElement, Context, Entity, EventEmitter, FontWeight, IntoElement, SharedString, Subscription,
    Window, div, prelude::*, px,
};

pub use on_screen::RoomOnScreen;

use crate::agent::AgentAvatarView;
use crate::data::agents::{AgentRecord, AgentState};
use crate::data::composer_settings::clamp_effort;
use crate::data::time::medium_date_time;
use crate::i18n::{I18n, Locale, Translate};
use crate::screens::composer::Composer;
use crate::screens::sidebar::{AgentPageData, Sidebar};
use crate::theme::tailwind as tw;
use crate::theme::{ActiveTheme, Appearance};
use crate::ui::{Icon, Tracked};

mod agent_card;
mod agent_card_hosts;
#[cfg(test)]
mod agent_card_tests;
mod agent_card_view;
mod agent_duplicate;
mod agent_room_switch;
mod auto_send;
#[cfg(test)]
mod chain_tests;
#[cfg(test)]
mod change_card_tests;
mod conversation;
#[cfg(test)]
mod conversation_tests;
mod editing;
mod editor;
mod editor_access;
mod editor_budget;
mod editor_chain;
mod editor_look;
mod editor_projects;
mod editor_role;
mod editor_sections;
mod editor_task_mode;
mod editor_templates;
mod execution;
mod memory;
mod memory_history;
mod memory_layers;
#[cfg(test)]
mod memory_tests;
mod on_screen;
mod page_tabs;
mod pr_reviews;
#[cfg(test)]
mod adjust_tests;
#[cfg(test)]
mod proposal_tests;
#[cfg(test)]
mod reaction_tests;
#[cfg(test)]
mod report_tests;
mod room;
mod room_answer_fold;
mod room_approvals;
#[cfg(test)]
mod room_approvals_tests;
mod room_bubble;
mod room_bulletin;
mod room_cards;
mod room_change_card;
mod room_changes;
#[cfg(test)]
mod room_checkin_tests;
mod room_checkins;
mod room_cleanup;
mod room_composer;
mod room_copy;
mod room_find;
mod room_day;
mod room_delivery;
mod room_dock;
mod room_drafts;
#[cfg(test)]
mod room_drafts_tests;
mod room_failure;
#[cfg(test)]
mod room_flat_tests;
mod room_flow;
mod room_focus;
mod room_handoff;
mod room_lead;
mod room_images;
#[cfg(test)]
mod room_images_tests;
mod room_items;
mod room_jump;
#[cfg(test)]
mod room_jump_tests;
mod room_limits;
mod room_list;
#[cfg(test)]
mod room_list_tests;
mod room_live;
mod room_live_actions;
mod room_live_poll;
#[cfg(test)]
mod room_live_tests;
mod room_live_text;
mod room_live_turn;
pub(crate) use room_live_turn::step_text;
mod room_markdown;
mod room_mentions;
mod room_adjust;
mod room_grant;
mod room_proposals;
mod room_question;
mod room_question_card;
mod room_question_steps;
#[cfg(test)]
mod room_question_tests;
mod room_queue;
#[cfg(test)]
mod room_queue_tests;
mod room_reactions;
mod room_recap;
mod room_receipt;
mod room_refresh;
mod room_replies;
#[cfg(test)]
mod room_replies_tests;
mod room_report;
mod room_routines;
mod room_rows;
mod room_running;
#[cfg(test)]
mod room_running_tests;
mod room_reply;
mod room_said;
mod room_steer;
mod room_subjects;
mod room_shipped;
mod room_source_group;
mod room_status_chips;
mod room_trail;
mod room_select;
#[cfg(test)]
mod room_select_tests;
mod room_sources;
mod room_steps;
#[cfg(test)]
mod room_steps_tests;
mod room_task_answer;
mod room_task_live;
#[cfg(test)]
mod room_task_live_tests;
#[cfg(test)]
mod room_tests;
mod room_timeline;
mod room_view;
mod routine_tools;
mod routines;
mod runs_on;
#[cfg(test)]
mod runs_on_tests;
mod source_form;
mod sources;
#[cfg(test)]
mod sources_tests;
mod spend;
mod team;
mod team_presence;
mod team_rooms;
mod team_state;
#[cfg(test)]
mod team_state_tests;
#[cfg(test)]
mod tests;
mod triggers;
mod triggers_ceiling;
#[cfg(test)]
mod triggers_tests;
mod triggers_wake;

pub enum AgentPageEvent {
    /// A conversation of the agent: its task, on that session.
    OpenSession { task_id: String, session_id: String },
    /// A task from the day's recap in the team room.
    OpenTask(String),
    /// One of the reviewer's pull request reviews: the hub on its code tab.
    OpenPullRequest(String),
    /// A task on its "Mudanças", from the room's change card.
    OpenTaskChanges(String),
    /// The change card's step: the task's own dock dialog, for the person
    /// to confirm there.
    DeliverTask {
        task_id: String,
        step: crate::data::task_delivery::DeliveryStep,
    },
    /// "Ler agora" on a source: read by the sources' clock's own path, so
    /// its news wakes the agent and the holds apply (`shell::sources`).
    ReadSource(Box<dcc_core::domain::agent_source::AgentSource>),
    /// "Rodar agora" on a routine: sent by the routines' clock's own path
    /// (`shell::routines`).
    RunRoutine(Box<dcc_core::domain::agent_routine::Routine>),
}

pub struct AgentPage {
    pub agent_id: String,
    sidebar: Entity<Sidebar>,
    composer: Entity<Composer>,
    pub(crate) role_open: bool,
    /// "Editar …", while open.
    pub(crate) editor: Option<(Entity<editor::AgentEditor>, Subscription)>,
    /// The shown agent's month (`spend`), read when it shows.
    pub(crate) spend: spend::SpendRead,
    /// "Nova rotina", while open (`routines`).
    pub(crate) routine_form: Option<routines::RoutineForm>,
    /// "Nova fonte", while open (`source_form`).
    pub(crate) source_form: Option<source_form::SourceForm>,
    /// The desktop the memory goes through (tests point it elsewhere).
    pub(crate) api: Option<crate::data::desktop_api::DesktopApi>,
    /// "Memória", made on the first render (its fields need the window).
    pub(crate) memory: Option<Entity<memory::MemoryCard>>,
    /// "Ao abrir o PR" of the agent on screen (`auto_send`).
    deliver_note: Option<auto_send::NoteField>,
    /// The team room, made the first time it shows.
    pub(crate) room: Option<(Entity<room::TeamRoom>, Subscription)>,
    /// The room is on screen instead of an agent's page.
    pub(crate) room_open: bool,
    /// The project whose room is open; none: the Geral room.
    pub(crate) room_project: Option<String>,
    /// The project rooms made with "Nova sala" (`data::agent_rooms`).
    pub(crate) rooms: Vec<String>,
    /// "Nova sala" lists the projects with no room.
    pub(crate) room_picker: bool,
    /// The room the agent's "Conversa" tab shows when the person picked
    /// one; none: the room it talked in last (`agent_room_switch`).
    pub(crate) agent_room: Option<Option<String>>,
    /// What the room's find bar opens on, once the room draws (`room_find`).
    pub(crate) room_find: Option<String>,
    /// The agent's page on its conversation or its settings (`page_tabs`).
    pub(crate) tab: page_tabs::AgentTab,
    /// The agent proposed the editor holds ("Editar antes").
    pub(crate) editing_proposal: Option<dcc_core::domain::agent_proposal::AgentProposal>,
    /// What the room's field starts with when it opens ("@Revisor ").
    room_draft: Option<String>,
    /// The agent card open on a face in the team's column (`agent_card`).
    pub(crate) card: agent_card::AgentCards,
    _sidebar: Subscription,
    /// Its mascot follows the blink and the triggers; its sources follow
    /// their clock.
    _mascot: [Subscription; 3],
}

impl EventEmitter<AgentPageEvent> for AgentPage {}

/// `runsOn`: provider · model · effort, or "the composer's".
pub fn runs_on(agent: &AgentRecord, composer: &Composer, cx: &gpui::App) -> SharedString {
    let provider = agent.provider_id.as_deref().and_then(|id| {
        composer
            .catalog
            .as_deref()?
            .iter()
            .find(|provider| provider.id.0 == id)
    });
    let Some(provider) = provider else {
        return cx.t("agents.page.runsOnCurrent");
    };
    let model = agent
        .model
        .as_deref()
        .and_then(|id| provider.models.iter().find(|model| model.id == id));
    // `agentEffortForModel`
    let effort = match (agent.effort.as_deref(), model) {
        (Some(effort), Some(model)) if !model.effort_levels.is_empty() => {
            Some(clamp_effort(effort, &model.effort_levels))
        }
        _ => None,
    };
    let parts: Vec<String> = [
        Some(provider.label.clone()),
        model.map(|model| model.label.clone()),
        effort.map(|effort| cx.t(&format!("composer.effort.{effort}")).to_string()),
    ]
    .into_iter()
    .flatten()
    .collect();
    parts.join(" · ").into()
}

impl AgentPage {
    pub fn new(
        agent_id: String,
        sidebar: Entity<Sidebar>,
        composer: Entity<Composer>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe = cx.observe(&sidebar, |_, _, cx| cx.notify());
        Self {
            agent_id,
            sidebar,
            composer,
            role_open: false,
            editor: None,
            api: if cfg!(test) {
                None
            } else {
                crate::data::desktop_api::DesktopApi::load()
            },
            spend: Default::default(),
            routine_form: None,
            source_form: None,
            memory: None,
            deliver_note: None,
            room: None,
            room_open: false,
            room_project: None,
            rooms: crate::data::agent_rooms::load(),
            room_picker: false,
            agent_room: None,
            room_find: None,
            tab: Default::default(),
            editing_proposal: None,
            room_draft: None,
            card: Default::default(),
            _sidebar: observe,
            _mascot: [
                cx.observe_global::<crate::agent::MascotBlink>(|_, cx| cx.notify()),
                cx.observe_global::<crate::data::agent_triggers::AgentTriggers>(|_, cx| {
                    cx.notify()
                }),
                cx.observe_global::<crate::data::agent_sources::Sources>(|_, cx| cx.notify()),
            ],
        }
    }

    pub fn show(&mut self, agent_id: String, cx: &mut Context<Self>) {
        self.room_open = false;
        self.tab = page_tabs::AgentTab::Settings;
        // Read again: the month moves while the page is away.
        self.spend = Default::default();
        self.routine_form = None;
        self.source_form = None;
        if self.agent_id != agent_id {
            self.agent_id = agent_id;
            self.role_open = false;
            self.editor = None;
            self.agent_room = None;
        }
        if let Some(memory) = &self.memory {
            let agent_id = self.agent_id.clone();
            memory.update(cx, |memory, cx| memory.show(&agent_id, cx));
        }
        cx.notify();
    }

    fn memory_card(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (agent_id, api) = (self.agent_id.clone(), self.api.clone());
        let card = self
            .memory
            .get_or_insert_with(|| cx.new(|cx| memory::MemoryCard::new(agent_id, api, window, cx)))
            .clone();
        // An agent keeps a layer per project it works in.
        let sidebar = self.sidebar.read(cx);
        let layers = sidebar
            .agents()
            .iter()
            .find(|agent| agent.id == self.agent_id)
            .map(|agent| {
                editor_projects::project_options(sidebar.projects())
                    .into_iter()
                    .filter(|(id, _)| agent.works_in(id))
                    .collect()
            })
            .unwrap_or_default();
        card.update(cx, |card, cx| card.set_layers(layers, cx));
        card.into_any_element()
    }

    fn section_title(text: SharedString, cx: &gpui::App) -> AnyElement {
        div()
            .mb(px(8.0))
            .text_size(px(11.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(cx.theme().colors.muted_foreground)
            .child(Tracked::new(text.to_uppercase(), 11.0, 0.08))
            .into_any_element()
    }

    fn card(cx: &gpui::App) -> gpui::Div {
        let colors = &cx.theme().colors;
        div()
            .rounded(px(18.0))
            .border_1()
            .border_color(colors.border.opacity(0.7))
            .bg(colors.card)
    }

    fn sessions(&self, data: &AgentPageData, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let dark = cx.theme().appearance == Appearance::Dark;
        let english = cx.global::<I18n>().locale() == Locale::En;
        let agent = &data.agent;
        let home = dcc_core::domain::agent_conversation::home_project_id(&agent.id);
        let rows: Vec<AnyElement> = agent
            .sessions
            .iter()
            .zip(&data.unread)
            // Its own conversation is the "Conversa" tab.
            .filter(|(session, _)| session.project_id != home)
            .enumerate()
            .map(|(index, (session, unread))| {
                let read = session.state == AgentState::Done && !unread;
                let name = data
                    .task_names
                    .get(&session.workspace_id)
                    .cloned()
                    .or_else(|| session.title.clone())
                    .unwrap_or_else(|| session.session_id.clone());
                let line: Vec<String> = [
                    data.project_labels.get(&session.project_id).cloned(),
                    Some(medium_date_time(&session.updated_at, english)),
                ]
                .into_iter()
                .flatten()
                .collect();
                let (state_text, state_color, weight) = if read {
                    (
                        cx.t("agents.state.finished"),
                        colors.muted_foreground,
                        FontWeight::NORMAL,
                    )
                } else if session.state == AgentState::NeedsYou {
                    (
                        cx.t(session.state.i18n_key()),
                        if dark { tw::AMBER_300 } else { tw::AMBER_700 }.hsla(),
                        FontWeight::NORMAL,
                    )
                } else if *unread {
                    (
                        cx.t(session.state.i18n_key()),
                        if dark {
                            tw::EMERALD_300
                        } else {
                            tw::EMERALD_700
                        }
                        .hsla(),
                        FontWeight::MEDIUM,
                    )
                } else {
                    (
                        cx.t(session.state.i18n_key()),
                        colors.muted_foreground,
                        FontWeight::NORMAL,
                    )
                };
                let (task_id, session_id) =
                    (session.workspace_id.clone(), session.session_id.clone());
                div()
                    .id(SharedString::from(format!("agent-session-{index}")))
                    .debug_selector(move || format!("agent-session-{index}"))
                    .flex()
                    .w_full()
                    .items_center()
                    .gap(px(12.0))
                    .px(px(16.0))
                    .py(px(12.0))
                    .cursor_pointer()
                    .hover(|row| row.bg(colors.accent.opacity(0.5)))
                    .when(index > 0, |row| {
                        row.border_t_1().border_color(colors.border.opacity(0.6))
                    })
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(AgentPageEvent::OpenSession {
                            task_id: task_id.clone(),
                            session_id: session_id.clone(),
                        })
                    }))
                    // A result already read shows the plain mascot.
                    .child(AgentAvatarView::new(
                        SharedString::from(format!("agent-session-avatar-{index}")),
                        &agent.avatar,
                        (!read).then_some(session.state),
                        28.0,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(colors.foreground)
                                    .child(name),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(11.0))
                                    .text_color(colors.muted_foreground)
                                    .child(line.join(" · ")),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(11.0))
                            .font_weight(weight)
                            .text_color(state_color)
                            .child(state_text),
                    )
                    .into_any_element()
            })
            .collect();
        let reviewer = agent.preset.as_deref() == Some(crate::data::agents::REVIEWER_PRESET);
        let title = cx.t(if reviewer {
            "agents.page.sessions"
        } else {
            "agents.page.agentSessions"
        });
        div()
            .child(Self::section_title(title, cx))
            .child(if rows.is_empty() {
                div()
                    .rounded(px(18.0))
                    .border_1()
                    .border_dashed()
                    .border_color(colors.border.opacity(0.7))
                    .px(px(20.0))
                    .py(px(24.0))
                    .text_size(px(13.0))
                    .text_color(colors.muted_foreground)
                    .child(cx.t(if reviewer {
                        "agents.page.noSessions"
                    } else {
                        "agents.page.agentNoSessions"
                    }))
                    .into_any_element()
            } else {
                Self::card(cx)
                    .debug_selector(|| "agent-sessions".into())
                    .overflow_hidden()
                    .children(rows)
                    .into_any_element()
            })
            .into_any_element()
    }
}

impl AgentPage {
    /// The agent's page, or its editor, beside the team (`team`).
    fn page_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.room_open && self.editor.is_none() {
            return self.room_element(None, window, cx);
        }
        // "Novo agente" has no conversation yet.
        if self.editor_is_for_agent(cx) {
            return self.tabbed_body(window, cx);
        }
        self.settings_body(window, cx)
    }

    /// "Configuração": the page as it is, or its editor.
    fn settings_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let Some(data) = self.sidebar.read(cx).agent_page(&self.agent_id) else {
            return div()
                .debug_selector(|| "agent-page-missing".into())
                .flex()
                .size_full()
                .items_center()
                .justify_center()
                .bg(colors.background)
                .text_size(px(13.0))
                .text_color(colors.muted_foreground)
                .child(cx.t("agents.page.missing"))
                .into_any_element();
        };
        // "Editar" takes the page, with a way back to it.
        if let Some((editor, _)) = &self.editor {
            return div()
                .id("agent-editor-page")
                .size_full()
                .min_h_0()
                .overflow_y_scroll()
                .bg(colors.background)
                .child(
                    div()
                        .mx_auto()
                        .max_w(px(640.0))
                        .px(px(32.0))
                        .py(px(32.0))
                        .child(editor.clone()),
                )
                .into_any_element();
        }
        let agent = data.agent.clone();
        let runs_on = runs_on(&agent, self.composer.read(cx), cx);
        let mood = self
            .sidebar
            .read(cx)
            .mood(&agent.id, cx)
            .unwrap_or_else(|| crate::agent::Mood::of(data.state, false, false));
        let header = div()
            .flex()
            .items_center()
            .gap(px(20.0))
            // On the room's clock, as the column's and the room's mascots.
            .child(
                crate::agent::MoodAvatarView::new("agent-page-avatar", &agent.avatar, mood, 88.0)
                    .on_clock(),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(22.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.foreground)
                            .child(agent.name.clone()),
                    )
                    .child(
                        div()
                            .mt(px(4.0))
                            .text_size(px(12.0))
                            .text_color(colors.muted_foreground)
                            .debug_selector(|| "agent-page-mood".into())
                            .child(format!("{} · {runs_on}", cx.t(mood.i18n_key()))),
                    ),
            )
            .child(
                crate::ui::Button::new("agent-page-edit")
                    .variant(crate::ui::ButtonVariant::Outline)
                    .size(crate::ui::ButtonSize::Default)
                    .text_size(14.0)
                    .on_click(cx.listener(|page, _, window, cx| page.open_editor(window, cx)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(Icon::new("pencil").size(16.0))
                            .child(cx.t("agents.page.edit")),
                    ),
            )
            // Another of the same on a different model, say.
            .child(
                crate::ui::Button::new("agent-page-duplicate")
                    .variant(crate::ui::ButtonVariant::Ghost)
                    .size(crate::ui::ButtonSize::Default)
                    .text_size(14.0)
                    .on_click(cx.listener(|page, _, window, cx| page.open_duplicate(window, cx)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(Icon::new("copy").size(16.0))
                            .child(cx.t("agents.page.duplicate")),
                    ),
            );
        // An agent works on a task's changes, so it is called from the task.
        let reviewer = agent.preset.as_deref() == Some(crate::data::agents::REVIEWER_PRESET);
        let how_to_call = Self::card(cx)
            .p(px(20.0))
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(cx.t("agents.page.howToCall")),
            )
            .child(
                div()
                    .mt(px(4.0))
                    .text_size(px(12.0))
                    .line_height(px(19.5))
                    .text_color(colors.muted_foreground)
                    .child(cx.t(if reviewer {
                        "agents.page.howToCallReviewer"
                    } else {
                        "agents.page.howToCallAgent"
                    })),
            );
        let triggers = self.triggers_card(&data, cx);
        let auto_send = self.auto_send_card(&data, window, cx);
        let spend = self.spend_card(agent.monthly_token_limit, cx);
        let routines = self.routines_card(cx);
        let sources = self.sources_card(cx);
        let sessions = self.sessions(&data, cx);
        let pr_reviews = self.pr_reviews(&data, cx);
        let memory = self.memory_card(window, cx);
        let extra = (!agent.extra_instructions.is_empty()).then(|| {
            div()
                .child(Self::section_title(cx.t("agents.editor.extra"), cx))
                .child(
                    Self::card(cx)
                        .px(px(20.0))
                        .py(px(16.0))
                        .text_size(px(13.0))
                        .line_height(px(21.1))
                        .text_color(colors.foreground)
                        .child(agent.extra_instructions.clone()),
                )
        });
        let open = self.role_open;
        let role = div()
            .child(
                div()
                    .id("agent-role-toggle")
                    .debug_selector(|| "agent-role-toggle".into())
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .text_color(colors.muted_foreground)
                    .hover(|toggle| toggle.text_color(colors.foreground))
                    .on_click(cx.listener(|page, _, _, cx| {
                        page.role_open = !page.role_open;
                        cx.notify();
                    }))
                    .child(
                        Icon::new(if open {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        })
                        .size(14.0),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(cx.t("agents.page.showRole")),
                    ),
            )
            .when(open, |section| {
                section
                    .child(
                        div()
                            .mt(px(8.0))
                            .text_size(px(11.0))
                            .line_height(px(17.9))
                            .text_color(colors.muted_foreground)
                            .child(cx.t("agents.page.roleHint")),
                    )
                    .child(
                        Self::card(cx)
                            .debug_selector(|| "agent-role".into())
                            .mt(px(8.0))
                            .px(px(20.0))
                            .py(px(16.0))
                            .text_size(px(12.0))
                            .line_height(px(19.5))
                            .text_color(colors.foreground)
                            .child(agent.role.clone()),
                    )
            });
        div()
            .id("agent-page")
            .debug_selector(|| "agent-page".into())
            .size_full()
            .min_h_0()
            .overflow_y_scroll()
            .bg(colors.background)
            .child(
                div()
                    .mx_auto()
                    .flex()
                    .flex_col()
                    .gap(px(32.0))
                    .max_w(px(768.0))
                    .px(px(32.0))
                    .py(px(32.0))
                    .child(header)
                    .children(triggers)
                    .children(auto_send)
                    .children(spend)
                    .child(routines)
                    .child(sources)
                    .child(how_to_call)
                    .child(sessions)
                    .children(pr_reviews)
                    .child(memory)
                    .children(extra)
                    .child(role),
            )
            .into_any_element()
    }
}
