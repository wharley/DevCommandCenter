//! The head of a conversation as Synara's mate thread has it: the agent's
//! face and name (the Coordinator's on the team's conversation) open its
//! panel, and what it runs on sits at the right as a pill (`runs_on_pill`),
//! changed there without leaving the conversation.

use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, Subscription, Window, div, prelude::*, px,
};

use super::editor::{AgentEditor, EditorEvent};
use super::editor_place::Computer;
use super::room::{RoomEvent, TeamRoom};
use crate::data::agents::AgentRecord;
use crate::data::machine_care::reachable;
use crate::project::ProviderIcon;
use crate::theme::ActiveTheme;
use dcc_core::domain::agent_guide::GUIDE_PRESET;
use dcc_core::domain::provider::ProviderDescriptor;

/// The pill's editor, made again when the stored agent changes.
pub(crate) struct Engine {
    stored: String,
    editor: Entity<AgentEditor>,
    _saved: Subscription,
}

/// What the pill shows, to know when the stored agent or the models it
/// names (read after the pill is first drawn) moved.
fn stored(agent: &AgentRecord, catalog: &[ProviderDescriptor]) -> String {
    let models: usize = catalog.iter().map(|provider| provider.models.len()).sum();
    format!(
        "{}|{:?}|{:?}|{:?}|{:?}|{}|{models}",
        agent.id,
        agent.provider_id,
        agent.model,
        agent.effort,
        agent.account_id,
        catalog.len()
    )
}

impl TeamRoom {
    /// Its face or name clicked: its panel.
    pub(super) fn toggle_info(&mut self, cx: &mut Context<Self>) {
        cx.emit(RoomEvent::ToggleInfo);
    }

    /// Who the conversation is with: the agent in focus, or the Coordinator
    /// on the team's.
    pub(super) fn strip_agent(&self, cx: &gpui::App) -> Option<AgentRecord> {
        let agents = self.team(cx);
        match &self.focus {
            Some(id) => agents.iter().find(|agent| agent.id == *id).cloned(),
            None => agents
                .iter()
                .find(|agent| agent.preset.as_deref() == Some(GUIDE_PRESET))
                .cloned(),
        }
    }

    /// What it runs on there, as it was last read.
    fn machine_engine(&self, agent: &AgentRecord, cx: &gpui::App) -> AnyElement {
        let colors = &cx.theme().colors;
        let (provider, model) = super::agent_card_view::runs_on(agent, self.composer.read(cx), cx);
        div()
            .debug_selector(|| "room-machine-engine".into())
            .flex_none()
            .max_w(px(260.0))
            .flex()
            .h(px(24.0))
            .items_center()
            .gap(px(5.0))
            .rounded_full()
            .px(px(9.0))
            .bg(colors.foreground.opacity(0.05))
            .text_size(px(11.5))
            .children(provider.map(|provider| ProviderIcon::new(&provider).size(12.0)))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.foreground)
                    .child(model),
            )
            .into_any_element()
    }

    /// "Roda em" for who the conversation is with; none while it is gone.
    pub(super) fn strip_engine(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let Some(agent) = self.strip_agent(cx) else {
            self.engine = None;
            return None;
        };
        // A machine that does not answer (or is older) changes nothing now.
        if !reachable(self.place.as_deref(), cx) || self.is_away(cx) {
            self.engine = None;
            return Some(self.machine_engine(&agent, cx));
        }
        let agent = match self.machine(cx) {
            Some(team) => team.own_record(&agent),
            None => agent,
        };
        let catalog = self
            .composer
            .read(cx)
            .catalog
            .as_deref()
            .cloned()
            .unwrap_or_default();
        let now = stored(&agent, &catalog);
        // Kept while its panel is open or a save is on the way.
        let busy = self.engine.as_ref().is_some_and(|engine| {
            let editor = engine.editor.read(cx);
            editor.picker.open || editor.saving
        });
        if !busy
            && self
                .engine
                .as_ref()
                .is_none_or(|engine| engine.stored != now)
        {
            let computers: Vec<_> = self.machine(cx).map(Computer::of).into_iter().collect();
            let editor = cx.new(|cx| {
                AgentEditor::new(agent, catalog, window, cx)
                    .with_computers(computers, None)
                    .pill_only()
            });
            let saved = cx.subscribe(&editor, |room, _, event, cx| {
                if matches!(event, EditorEvent::Saved) && !cfg!(test) {
                    room.sidebar
                        .update(cx, |sidebar, cx| sidebar.reload_now(cx));
                }
            });
            self.engine = Some(Engine {
                stored: now,
                editor,
                _saved: saved,
            });
        }
        self.engine
            .as_ref()
            .map(|engine| engine.editor.clone().into_any_element())
    }
}
