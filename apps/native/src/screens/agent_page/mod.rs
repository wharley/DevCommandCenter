//! A DCC agent's page (`AgentPage`), in the center: its conversation, with
//! the panel its name opens beside it (`agent_info`, Synara's mate info)
//! and the sheet the panel's gear opens (`agent_sheet`). It reads the
//! sidebar, which reads the agents every few seconds.

use gpui::{
    AnyElement, Context, Entity, EventEmitter, FontWeight, IntoElement, SharedString, Subscription,
    Window, div, prelude::*, px,
};

#[cfg(test)]
pub(crate) use editor_role::blank_agent;
pub use on_screen::RoomOnScreen;

use crate::data::agents::AgentRecord;
use crate::data::composer_settings::clamp_effort;
use crate::i18n::Translate;
use crate::screens::composer::Composer;
use crate::screens::sidebar::Sidebar;
use crate::theme::ActiveTheme;
use crate::ui::Tracked;

#[cfg(test)]
mod adjust_tests;
mod agent_activity;
mod agent_card;
mod agent_card_hosts;
mod agent_card_needs;
#[cfg(test)]
mod agent_card_tests;
mod agent_card_view;
mod agent_info;
mod agent_library;
mod agent_sheet;
mod agent_watches;
mod auto_send;
#[cfg(test)]
mod chain_tests;
#[cfg(test)]
mod change_card_tests;
#[cfg(test)]
mod room_pr_ask_tests;
#[cfg(test)]
mod room_reply_images_tests;
mod conversation;
#[cfg(test)]
mod conversation_tests;
mod editing;
mod editor;
mod editor_access;
mod editor_budget;
mod editor_chain;
mod editor_delete;
mod editor_fill;
mod editor_look;
mod editor_new;
#[cfg(test)]
mod editor_new_tests;
#[cfg(test)]
mod machine_cards_tests;
mod editor_paths;
mod editor_place;
mod editor_projects;
mod editor_role;
mod editor_sheet;
mod editor_task_mode;
mod editor_templates;
mod execution;
mod memory;
mod memory_history;
mod memory_layers;
#[cfg(test)]
mod memory_tests;
mod on_screen;
#[cfg(test)]
mod proposal_tests;
#[cfg(test)]
mod reaction_tests;
#[cfg(test)]
mod report_tests;
mod room;
mod room_answer_fold;
mod room_pr_ask;
mod room_pr_ask_view;
mod room_reply_images;
mod room_approvals;
#[cfg(test)]
mod room_approvals_tests;
mod room_away;
mod room_bubble;
mod room_cards;
mod room_change_card;
mod room_changes;
#[cfg(test)]
mod room_checkin_tests;
mod room_checkins;
mod room_cleanup;
mod room_composer;
mod room_coordinator;
mod room_copy;
mod room_day;
mod room_delivery;
mod room_dock;
mod room_drafts;
#[cfg(test)]
mod room_drafts_tests;
mod room_engine;
mod room_failure;
mod room_family;
mod room_find;
#[cfg(test)]
mod room_flat_tests;
mod room_flow;
mod room_focus;
mod room_handoff;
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
mod room_loading;
mod room_machine_send;
mod room_watches;
pub(crate) use room_live_turn::step_text;
pub(crate) use room_waiting::names_list;
mod room_adjust;
mod room_grant;
mod room_markdown;
mod room_mentions;
mod room_old_source;
mod room_paused;
mod room_proposals;
mod room_question;
mod room_question_card;
mod room_question_keys;
mod room_question_steps;
#[cfg(test)]
mod room_question_tests;
mod room_queue;
#[cfg(test)]
mod room_queue_tests;
mod room_reactions;
mod room_receipt;
mod room_refresh;
mod room_replies;
#[cfg(test)]
mod room_replies_tests;
mod room_reply;
mod room_report;
mod room_routines;
mod room_rows;
mod room_running;
#[cfg(test)]
mod room_running_tests;
mod room_said;
mod room_select;
#[cfg(test)]
mod room_select_tests;
mod room_shipped;
mod room_steer;
mod room_suggestion;
mod room_task_answer;
mod room_task_live;
mod room_task_place;
#[cfg(test)]
mod room_task_live_tests;
#[cfg(test)]
mod room_tests;
mod room_timeline;
mod room_view;
mod room_waiting;
mod routine_tools;
mod routines;
mod runs_on;
mod runs_on_pill;
#[cfg(test)]
mod runs_on_tests;
mod spend;
mod team;
mod team_computer_cards;
pub(crate) mod team_computers;
#[cfg(test)]
mod team_computers_tests;
pub(crate) mod team_foot;
mod team_hello;
mod team_menu;
mod team_order;
mod team_source;
mod team_state;
#[cfg(test)]
mod team_state_tests;
#[cfg(test)]
mod tests;
mod trigger_turns;
#[cfg(test)]
mod trigger_turns_tests;
mod triggers;
mod triggers_ceiling;
#[cfg(test)]
mod triggers_tests;
mod triggers_wake;

pub enum AgentPageEvent {
    /// A conversation of the agent: its task, on that session.
    OpenSession { task_id: String, session_id: String },
    /// A task, on its conversation.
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
    /// "Rodar agora" on a routine: sent by the routines' clock's own path
    /// (`shell::routines`).
    RunRoutine(Box<dcc_core::domain::agent_routine::Routine>),
    /// The foot's line: Configurações › Conectores (`team_foot`).
    OpenConnectors,
    /// The same line of a machine's team: Conectores on that machine.
    OpenMachineConnectors(String),
    /// "Ver máquina" (`team_computer_cards`): the Máquinas page.
    OpenMachines,
}

pub struct AgentPage {
    pub agent_id: String,
    sidebar: Entity<Sidebar>,
    composer: Entity<Composer>,
    /// "Editar …", while open.
    pub(crate) editor: Option<(Entity<editor::AgentEditor>, Subscription)>,
    /// The panel beside the conversation (`agent_info`).
    pub(crate) info: agent_info::InfoPanel,
    /// What the sheet shows (`agent_sheet`).
    pub(crate) sheet_view: agent_sheet::SheetView,
    /// The agent's trigger waiting for "Passar" (`trigger_turns`).
    passing: Option<(String, dcc_core::domain::agent_trigger::Trigger)>,
    /// "Nova rotina", while open (`routines`).
    pub(crate) routine_form: Option<routines::RoutineForm>,
    /// The desktop the memory goes through (tests point it elsewhere).
    pub(crate) api: Option<crate::data::desktop_api::DesktopApi>,
    /// "Memória", made on the first render (its fields need the window).
    pub(crate) memory: Option<Entity<memory::MemoryCard>>,
    /// "Ao abrir o PR" of the agent on screen (`auto_send`).
    deliver_note: Option<auto_send::NoteField>,
    /// The team room, made the first time it shows.
    pub(crate) room: Option<(Entity<room::TeamRoom>, Subscription)>,
    /// The machine whose team shows (`team_source`); none: this computer.
    pub(crate) place: Option<String>,
    /// The other computers' rooms, as they were left.
    rooms: std::collections::HashMap<Option<String>, (Entity<room::TeamRoom>, Subscription)>,
    /// The computer on screen, kept between runs.
    scope: crate::data::team_scope::TeamScope,
    /// The computer it was left on, until the page first opens.
    saved_place: Option<String>,
    /// The room is on screen instead of an agent's page.
    pub(crate) room_open: bool,
    /// "Parar todos os agentes…" asked (`team_foot`).
    pub(crate) confirm_stop_all: bool,
    /// Connectors on, for the foot's line (`team_foot`); unread yet: none.
    pub(crate) connectors_on: Option<usize>,
    /// What the room's find bar opens on, once the room draws (`room_find`).
    pub(crate) room_find: Option<String>,
    /// The agent proposed the editor holds ("Editar antes").
    pub(crate) editing_proposal: Option<dcc_core::domain::agent_proposal::AgentProposal>,
    /// What the room's field starts with when it opens ("@Revisor ").
    room_draft: Option<String>,
    /// "Diga oi" seen (`team_hello`).
    pub(crate) arrival: crate::data::team_arrival::TeamArrival,
    /// The agent card open on a face in the team's column (`agent_card`).
    pub(crate) card: agent_card::AgentCards,
    _sidebar: Subscription,
    /// Its mascot follows the blink and the triggers.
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
        let observe = cx.observe(&sidebar, |page, _, cx| {
            page.follow_computers(cx);
            page.follow_new_agent(cx);
            cx.notify()
        });
        let scope = crate::data::team_scope::TeamScope::load(
            (!cfg!(test))
                .then(|| crate::prefs::native_file("agents-computer.json"))
                .as_deref(),
        );
        Self {
            agent_id,
            sidebar,
            composer,
            editor: None,
            api: if cfg!(test) {
                None
            } else {
                crate::data::desktop_api::DesktopApi::load()
            },
            info: Default::default(),
            sheet_view: Default::default(),
            passing: None,
            routine_form: None,
            memory: None,
            deliver_note: None,
            room: None,
            place: None,
            rooms: Default::default(),
            saved_place: scope.machine.clone(),
            scope,
            room_open: false,
            confirm_stop_all: false,
            connectors_on: None,
            room_find: None,
            editing_proposal: None,
            room_draft: None,
            arrival: {
                let mut arrival = crate::data::team_arrival::TeamArrival::load(
                    (!cfg!(test))
                        .then(|| crate::prefs::native_file("team-arrival.json"))
                        .as_deref(),
                );
                // Tests open the sheet themselves.
                arrival.hello_seen |= cfg!(test);
                arrival
            },
            card: Default::default(),
            _sidebar: observe,
            _mascot: [
                cx.observe_global::<crate::agent::MascotBlink>(|_, cx| cx.notify()),
                cx.observe_global::<crate::data::agent_triggers::AgentTriggers>(|_, cx| {
                    cx.notify()
                }),
                cx.observe_global::<crate::data::machine_care::MachineCare>(|_, cx| cx.notify()),
            ],
        }
    }

    /// The agent's conversation (its face in the team's column, a pass).
    pub fn show_conversation(&mut self, agent_id: String, cx: &mut Context<Self>) {
        self.show(agent_id, cx);
    }

    /// The agent's conversation.
    pub fn show(&mut self, agent_id: String, cx: &mut Context<Self>) {
        // On the computer it lives on.
        let place = crate::data::agent_place::machine_of(&agent_id).map(str::to_string);
        self.set_place(place, cx);
        self.room_open = false;
        self.info.shown = [0, 0];
        self.routine_form = None;
        if self.agent_id != agent_id {
            self.agent_id = agent_id;
            self.editor = None;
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
        let layers = self
            .team(cx)
            .iter()
            .find(|agent| agent.id == self.agent_id)
            .map(|agent| {
                // As its own computer names them: a note goes back there.
                let (agent, projects) = match self.machine(cx) {
                    Some(team) => (team.own_record(agent), team.projects.clone()),
                    None => (
                        agent.clone(),
                        editor_projects::project_options(sidebar.projects()),
                    ),
                };
                projects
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
}

impl AgentPage {
    /// Beside the team (`team`): the conversation with its panel, or "Novo
    /// agente" asked in steps.
    fn page_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some((editor, _)) = &self.editor
            && editor.read(cx).is_new()
        {
            return self.new_agent_body(editor.clone(), cx);
        }
        let colors = cx.theme().colors.clone();
        let focus = (!self.room_open).then(|| self.agent_id.clone());
        let known = focus.as_ref().is_none_or(|id| {
            self.team(cx)
                .iter()
                .any(|agent| agent.id == *id)
        });
        if !known {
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
        }
        let room = self.room_element(focus, window, cx);
        let info = self.info_panel(cx);
        div()
            .flex()
            .size_full()
            .min_h_0()
            .child(div().flex_1().min_w_0().h_full().child(room))
            .children(info)
            .into_any_element()
    }

    /// "Novo agente" (or an agent proposed), on the page in its steps.
    fn new_agent_body(
        &mut self,
        editor: gpui::Entity<editor::AgentEditor>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id("agent-editor-page")
            .size_full()
            .min_h_0()
            .overflow_y_scroll()
            .bg(cx.theme().colors.background)
            .child(
                div()
                    .mx_auto()
                    .max_w(px(640.0))
                    .px(px(32.0))
                    .py(px(32.0))
                    .child(editor),
            )
            .into_any_element()
    }
}
