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
use crate::data::machine_lists::Reach;
use crate::data::task_place::TaskPlace;
use crate::data::tasks::TaskSummary;
use crate::i18n::Translate;
use crate::screens::agent_page::team_computers::here;
use crate::ui::{Icon, MenuEntry, MenuItem};

/// Who a task in `project_id` can be passed to.
pub(crate) fn colleagues<'a, 'p>(
    agents: &'a [AgentRecord],
    project_id: &'p str,
) -> impl Iterator<Item = &'a AgentRecord> + use<'a, 'p> {
    agents.iter().filter(move |agent| {
        let preset = agent.preset.as_deref();
        preset != Some(GUIDE_PRESET)
            && preset != Some(REVIEWER_PRESET)
            && agent.works_in(project_id)
    })
}

/// Who `task` can be passed to, and the name of each one's computer: the
/// colleagues that live where it runs first, then this computer's, who go
/// there as visitors.
fn hands<'a>(sidebar: &'a Sidebar, task: &TaskSummary) -> Vec<(&'a AgentRecord, Option<String>)> {
    // The agents' projects are this Mac's.
    let project = TaskPlace::project_here(&task.id).unwrap_or_else(|| task.project_id.clone());
    let there = TaskPlace::machine_of(&task.root_path)
        .and_then(|machine| sidebar.machine_team(&machine))
        .filter(|team| team.reach != Reach::Away);
    let mut hands: Vec<(&AgentRecord, Option<String>)> = there
        .into_iter()
        .flat_map(|team| {
            colleagues(team.agents.as_deref().unwrap_or_default(), &project)
                .map(|agent| (agent, Some(team.name.clone())))
                .collect::<Vec<_>>()
        })
        .collect();
    hands.extend(colleagues(sidebar.agents(), &project).map(|agent| (agent, None)));
    hands
}

/// The submenu; none when nobody works in the task's project.
pub(super) fn hand_entry(
    sidebar: &Sidebar,
    task: &TaskSummary,
    cx: &mut Context<Sidebar>,
) -> Option<MenuEntry> {
    let entity = cx.entity().downgrade();
    let hands = hands(sidebar, task);
    // Two computers' in one list: each says whose it is.
    let mixed = hands.iter().any(|(_, there)| there.is_some())
        && hands.iter().any(|(_, there)| there.is_none());
    let entries: Vec<MenuEntry> = hands
        .into_iter()
        .map(|(agent, there)| {
            let (entity, task_id, agent_id) = (entity.clone(), task.id.clone(), agent.id.clone());
            let item = MenuItem::new(agent.name.clone(), move |_, cx| {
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
            ));
            match there {
                _ if !mixed => item,
                Some(name) => item.detail(name),
                None => item.detail(here(cx)),
            }
            .into()
        })
        .collect();
    (!entries.is_empty()).then(|| MenuEntry::Submenu {
        label: cx.t("agents.call.handTo"),
        icon: Some(Icon::new("users-round").stroke(1.9)),
        entries,
    })
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext, TestAppContext};

    use super::*;
    use crate::data::loader::SidebarData;
    use crate::data::machine_team::MachineTeam;

    fn agent(id: &str, preset: Option<&str>, project: &str) -> AgentRecord {
        AgentRecord {
            id: id.into(),
            name: "Backend".into(),
            preset: preset.map(str::to_string),
            projects: vec![project.into()],
            ..crate::screens::agent_page::blank_agent()
        }
    }

    #[gpui::test]
    fn a_task_goes_to_the_colleagues_of_its_computer_and_to_the_ones_here(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let seen = dir.path().join("seen.json");
        cx.update(|cx| {
            crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
            cx.set_global(crate::theme::Theme::new(
                crate::theme::ThemePreference::Light,
                gpui::WindowAppearance::Light,
            ));
            crate::ui::text_input::bind_keys(cx);
        });
        let sidebar = cx.new(|cx| Sidebar::new(false, false, false, seen, cx));
        let there = |reach| MachineTeam {
            machine: "vps".into(),
            name: "VPS Exemplo".into(),
            reach,
            agents: Some(vec![
                agent("dev@vps", None, "shop"),
                agent("other@vps", None, "elsewhere"),
                agent("rev@vps", Some(REVIEWER_PRESET), "shop"),
            ]),
            ..MachineTeam::default()
        };
        let names = |root: &str, reach, cx: &mut TestAppContext| -> Vec<String> {
            let task = TaskSummary {
                project_id: "shop".into(),
                root_path: root.into(),
                ..TaskSummary::test("t")
            };
            sidebar.update(cx, |sidebar, cx| {
                sidebar.apply_for_tests(
                    SidebarData {
                        agents: vec![agent("dev", None, "shop")],
                        machine_teams: vec![there(reach)],
                        ..SidebarData::default()
                    },
                    cx,
                );
                hands(sidebar, &task)
                    .into_iter()
                    .map(|(agent, _)| agent.id.clone())
                    .collect()
            })
        };
        let root = crate::data::machines::machine_path("vps", "/shop");
        assert_eq!(names(&root, Reach::Online, cx), ["dev@vps", "dev"]);
        // Nobody of a machine that is away, or for a task of this computer.
        assert_eq!(names(&root, Reach::Away, cx), ["dev"]);
        assert_eq!(names("/shop", Reach::Online, cx), ["dev"]);
    }
}
