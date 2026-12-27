//! What a machine's agents propose, answered from its room: each answer
//! goes to that machine under its own ids, and this computer's agents of
//! the same id keep what they had.

use dcc_core::domain::agent_change::{AgentChange, Change, TriggerSwitch};
use dcc_core::domain::agent_proposal::{AgentProposal, proposal_draft};
use dcc_server::team_care::TeamCare;
use gpui::{AppContext, Entity, Modifiers, TestAppContext, VisualTestContext, WindowAppearance};

use super::AgentPage;
use crate::data::agent_triggers::{AgentTriggers, Trigger};
use crate::data::agents::AgentRecord;
use crate::data::desktop_api::DesktopApi;
use crate::data::loader::SidebarData;
use crate::data::machine_care::marked;
use crate::data::machine_lists::Reach;
use crate::data::machine_team::MachineTeam;
use crate::screens::composer::Composer;
use crate::screens::sidebar::Sidebar;
use crate::test_support::{desktop_done, fake_desktop_routes};
use crate::theme::{Theme, ThemePreference};

fn agent(id: &str) -> AgentRecord {
    AgentRecord {
        id: id.into(),
        name: "Suporte".into(),
        role: "r".into(),
        ..super::blank_agent()
    }
}

/// The room of "vps", whose "sup" proposed `care`; "sup" is here too.
fn room_with(
    care: TeamCare,
    cx: &mut TestAppContext,
) -> (Entity<AgentPage>, &mut VisualTestContext) {
    let dir = tempfile::tempdir().unwrap();
    let seen = dir.path().join("seen.json");
    let switches = dir.path().join("agent-triggers.json");
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
        cx.set_global(AgentTriggers::load(switches));
    });
    let (page, cx) = cx.add_window_view(move |window, cx| {
        let sidebar = cx.new(|cx| Sidebar::new(false, false, false, seen, cx));
        let composer = cx.new(|cx| Composer::new(window, cx));
        AgentPage::new("sup".into(), sidebar, composer, cx)
    });
    cx.simulate_resize(gpui::size(gpui::px(1200.0), gpui::px(1600.0)));
    page.update(cx, |page, cx| {
        page.sidebar.update(cx, |sidebar, cx| {
            let there = MachineTeam {
                machine: "vps".into(),
                name: "VPS Exemplo".into(),
                reach: Reach::Online,
                agents: Some(vec![agent("sup@vps")]),
                projects: vec![("p-vps".into(), "Checkout".into())],
                care: Some(marked("vps", care)),
                ..MachineTeam::default()
            };
            let data = SidebarData {
                agents: vec![agent("sup")],
                machine_teams: vec![there],
                ..SidebarData::default()
            };
            sidebar.apply_for_tests(data, cx)
        });
        page.open_team(Some("vps".into()), cx);
    });
    cx.run_until_parked();
    (page, cx)
}

fn answer_with(port: u16, page: &Entity<AgentPage>, cx: &mut VisualTestContext) {
    page.update(cx, |page, cx| {
        let room = page.room.as_ref().unwrap().0.clone();
        room.update(cx, |room, _| {
            room.api = Some(DesktopApi::new(port, "k").on_machine("vps"));
        });
    });
}

fn click(selector: &'static str, cx: &mut VisualTestContext) {
    let at = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(at.center(), Modifiers::none());
    cx.run_until_parked();
}

fn grant(id: &str, trigger: Trigger, deliver: Option<(bool, bool)>) -> AgentChange {
    AgentChange {
        id: id.into(),
        agent_id: "sup".into(),
        session_id: "s".into(),
        change: Change::Grants {
            agent_id: "sup".into(),
            review: None,
            review_projects: None,
            deliver,
            deliver_projects: None,
            fix_in_task: None,
            triggers: vec![TriggerSwitch {
                trigger,
                before: false,
                after: true,
            }],
        },
        reason: "Aviso mais cedo.".into(),
        created_at: "2026-12-27T10:00:00Z".into(),
    }
}

#[gpui::test]
fn a_grant_is_written_by_the_machine(cx: &mut TestAppContext) {
    let care = TeamCare {
        changes: vec![
            grant("g-1", Trigger::CiFailed, None),
            grant("g-2", Trigger::CiFailed, Some((false, true))),
        ],
        ..TeamCare::default()
    };
    let (port, desktop) = fake_desktop_routes(vec![
        (
            "/api/v1/machines/vps/proxy/api/v1/agents/sup/triggers",
            200,
            "{}".into(),
        ),
        (
            "/api/v1/machines/vps/proxy/api/v1/agent-changes/g-1/dismiss",
            200,
            r#"{"answered":true}"#.into(),
        ),
    ]);
    let (page, cx) = room_with(care, cx);
    answer_with(port, &page, cx);
    // What the machine does not do by itself yet stays, unanswered.
    click("room-change-apply-1", cx);
    assert!(cx.debug_bounds("room-agent-change-1").is_some());
    click("room-change-apply-0", cx);
    assert!(desktop_done(&desktop, || cx.run_until_parked()));
    let asked = desktop.join().unwrap();
    let written: serde_json::Value = serde_json::from_str(&asked[0].1).unwrap();
    assert_eq!(written["kind"], "grant");
    assert!(asked[1].0.ends_with("/agent-changes/g-1/dismiss"));
    cx.update(|_, cx| assert!(!cx.global::<AgentTriggers>().any_on("sup")));
}

#[gpui::test]
fn an_agent_proposed_is_made_there_and_edited_with_its_projects(cx: &mut TestAppContext) {
    let draft = proposal_draft(
        "Banco",
        "Cuida do banco",
        "Olhe o banco",
        None,
        vec!["p-vps".into()],
        Default::default(),
    )
    .unwrap();
    let care = TeamCare {
        proposals: vec![AgentProposal {
            id: "p-1".into(),
            agent_id: "sup".into(),
            session_id: "s".into(),
            draft,
            created_at: "2026-12-27T10:00:00Z".into(),
        }],
        ..TeamCare::default()
    };
    let (port, desktop) = fake_desktop_routes(vec![(
        "/api/v1/machines/vps/proxy/api/v1/agents/sup/proposals/p-1/accept",
        200,
        r#"{"agentId":"new"}"#.into(),
    )]);
    let (page, cx) = room_with(care, cx);
    click("room-proposal-edit-0", cx);
    page.update(cx, |page, cx| {
        let (editor, _) = page.editor.as_ref().unwrap();
        let editor = editor.read(cx);
        assert_eq!(editor.home_name(), Some("VPS Exemplo"));
        assert_eq!(editor.projects, ["p-vps"]);
        assert_eq!(
            editor.project_options,
            [("p-vps".into(), "Checkout".into())]
        );
        page.open_team(Some("vps".into()), cx);
    });
    cx.run_until_parked();
    answer_with(port, &page, cx);
    click("room-proposal-create-0", cx);
    assert!(desktop_done(&desktop, || cx.run_until_parked()));
    assert_eq!(desktop.join().unwrap().len(), 1);
}
