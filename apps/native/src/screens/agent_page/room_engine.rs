//! The head of the team's conversation as Synara's mate thread has it: the
//! Coordinator's face and name open its profile, and what it runs on sits
//! at the right as a pill (`runs_on_pill`), changed there without leaving
//! the conversation.

use gpui::{AnyElement, AppContext, Context, Entity, Subscription, Window, prelude::*};

use super::editor::{AgentEditor, EditorEvent};
use super::room::{RoomEvent, TeamRoom};
use crate::data::agents::AgentRecord;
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
    /// The Coordinator's id, when it is on the team.
    pub(super) fn coordinator_id(&self, cx: &gpui::App) -> Option<String> {
        self.sidebar
            .read(cx)
            .agents()
            .iter()
            .find(|agent| agent.preset.as_deref() == Some(GUIDE_PRESET))
            .map(|agent| agent.id.clone())
    }

    /// Its face or name clicked: its profile.
    pub(super) fn open_coordinator_profile(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.coordinator_id(cx) {
            cx.emit(RoomEvent::OpenAgent(id));
        }
    }

    /// "Roda em" for the Coordinator; none while it is not on the team.
    pub(super) fn coordinator_engine(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let agent = self
            .sidebar
            .read(cx)
            .agents()
            .iter()
            .find(|agent| agent.preset.as_deref() == Some(GUIDE_PRESET))
            .cloned();
        let Some(agent) = agent else {
            self.engine = None;
            return None;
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
            editor.runs_on.open || editor.saving
        });
        if !busy
            && self
                .engine
                .as_ref()
                .is_none_or(|engine| engine.stored != now)
        {
            let editor = cx.new(|cx| AgentEditor::new(agent, catalog, window, cx).pill_only());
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
