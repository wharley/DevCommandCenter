//! "Passar para um agente…" in a task's "…" menu (Orca's "Hand to bot…"):
//! the colleagues that work in the task's project, each with its face. The
//! Coordinator is asked in its conversation and the Reviewer from the
//! delivery menu, so neither is here. A pick opens the task with the agent
//! called in it (`SidebarEvent::HandTask`).

use dcc_core::domain::agent::REVIEWER_PRESET;
use dcc_core::domain::agent_guide::GUIDE_PRESET;
use gpui::{Context, SharedString};

use super::{Sidebar, SidebarEvent};
use crate::agent::AgentAvatarView;
use crate::data::agents::AgentRecord;
use crate::data::task_place::TaskPlace;
use crate::data::tasks::TaskSummary;
use crate::i18n::Translate;
use crate::ui::{Icon, MenuEntry, MenuItem};

/// Who a task in `project_id` can be passed to.
pub(crate) fn colleagues<'a>(
    agents: &'a [AgentRecord],
    project_id: &'a str,
) -> impl Iterator<Item = &'a AgentRecord> {
    agents.iter().filter(move |agent| {
        let preset = agent.preset.as_deref();
        preset != Some(GUIDE_PRESET)
            && preset != Some(REVIEWER_PRESET)
            && agent.works_in(project_id)
    })
}

/// The submenu; none when nobody works in the task's project.
pub(super) fn hand_entry(
    sidebar: &Sidebar,
    task: &TaskSummary,
    cx: &mut Context<Sidebar>,
) -> Option<MenuEntry> {
    let entity = cx.entity().downgrade();
    // The agents' projects are this Mac's.
    let project = TaskPlace::project_here(&task.id).unwrap_or_else(|| task.project_id.clone());
    let entries: Vec<MenuEntry> = colleagues(sidebar.agents(), &project)
        .map(|agent| {
            let (entity, task_id, agent_id) = (entity.clone(), task.id.clone(), agent.id.clone());
            MenuItem::new(agent.name.clone(), move |_, cx| {
                let _ = entity.update(cx, |_, cx| {
                    cx.emit(SidebarEvent::HandTask {
                        task_id: task_id.clone(),
                        agent_id: agent_id.clone(),
                    })
                });
            })
            .leading(AgentAvatarView::new(
                SharedString::from(format!("hand-to-{}-{}", task.id, agent.id)),
                &agent.avatar,
                None,
                16.0,
            ))
            .into()
        })
        .collect();
    (!entries.is_empty()).then(|| MenuEntry::Submenu {
        label: cx.t("agents.call.handTo"),
        icon: Some(Icon::new("users-round").stroke(1.9)),
        entries,
    })
}
