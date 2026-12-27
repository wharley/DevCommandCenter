//! "Um PR, um Revisor" on the triggers' card, headlessly: a machine's
//! Reviewer and this computer's have the same id and a project of the same
//! repository, so each check is that only one of them answers.

use dcc_server::team_care::TeamCare;
use dcc_tauri::agent_triggers::AgentTriggers as Triggers;
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};

use super::AgentPage;
use super::agent_sheet::SheetView;
use super::room_tests::agent;
use super::team_hello::tests::page_with;
use crate::data::agent_triggers::{AgentTriggers, Trigger};
use crate::data::agents::{AgentRecord, REVIEWER_PRESET};
use crate::data::desktop_api::DesktopApi;
use crate::data::loader::SidebarData;
use crate::data::machine_care::{marked, triggers_for, triggers_of};
use crate::data::machine_lists::Reach;
use crate::data::machine_team::MachineTeam;
use crate::data::repository_places::RepositoryPlace;
use crate::test_support::{desktop_done, fake_desktop_routes};

const HERE: &str = "rev";
const THERE: &str = "rev@vps";
const ROUTE: &str = "/api/v1/machines/vps/proxy/api/v1/agents/rev/triggers";

pub(super) fn reviewer(id: &str) -> AgentRecord {
    agent(id, "Revisor", REVIEWER_PRESET, Vec::new())
}

fn place(machine: Option<&str>, project: &str, repository: &str, name: &str) -> RepositoryPlace {
    RepositoryPlace {
        machine: machine.map(str::to_string),
        project_id: project.into(),
        repository: repository.into(),
        name: name.into(),
    }
}

/// Checkout on both computers, Site only on the machine.
pub(super) fn places() -> Vec<RepositoryPlace> {
    vec![
        place(None, "mac-checkout", "acme/checkout", "Checkout"),
        place(Some("vps"), "vps-checkout", "acme/checkout", "Checkout"),
        place(Some("vps"), "vps-site", "acme/site", "Site"),
    ]
}

pub(super) fn machine(reach: Reach, works_alone: bool, on: &[Trigger]) -> MachineTeam {
    let mut triggers = Triggers::from_value(serde_json::Value::Null);
    for trigger in on {
        triggers.set(HERE, *trigger, true);
    }
    let care = TeamCare {
        triggers: triggers.to_value(),
        works_alone,
        ..TeamCare::default()
    };
    MachineTeam {
        machine: "vps".into(),
        name: "VPS Exemplo".into(),
        reach,
        agents: Some(vec![reviewer(THERE)]),
        projects: vec![
            ("vps-checkout".into(), "Checkout".into()),
            ("vps-site".into(), "Site".into()),
        ],
        care: Some(marked("vps", care)),
        ..MachineTeam::default()
    }
}

/// The sheet of `open` on its triggers; `here`: what this computer's
/// Reviewer keeps on.
fn sheet<'a>(
    open: &str,
    here: &[Trigger],
    team: MachineTeam,
    cx: &'a mut TestAppContext,
) -> (Entity<AgentPage>, &'a mut VisualTestContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut triggers = AgentTriggers::load(dir.path().join("agent-triggers.json"));
    for trigger in here {
        triggers.set(HERE, *trigger, true);
    }
    cx.update(|cx| cx.set_global(triggers));
    let (page, cx) = page_with(vec![reviewer(HERE)], cx);
    cx.simulate_resize(gpui::size(gpui::px(1100.0), gpui::px(2400.0)));
    page.update_in(cx, |page, window, cx| {
        page.arrival.hello_seen = true;
        page.sidebar.update(cx, |sidebar, cx| {
            let data = SidebarData {
                agents: vec![reviewer(HERE)],
                machine_teams: vec![team],
                repository_places: places(),
                ..SidebarData::default()
            };
            sidebar.apply_for_tests(data, cx)
        });
        page.open_sheet_on(open.into(), SheetView::Triggers, window, cx);
    });
    cx.run_until_parked();
    (page, cx)
}

fn click(selector: &'static str, cx: &mut VisualTestContext) {
    let at = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(at.center(), Modifiers::none());
    cx.run_until_parked();
}

fn on(agent: &str, trigger: Trigger, cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| {
        triggers_of(agent, cx).is_some_and(|(triggers, id)| triggers.is_on(id, trigger))
    })
}

fn said(
    page: &Entity<AgentPage>,
    id: &str,
    trigger: Trigger,
    cx: &mut VisualTestContext,
) -> String {
    page.read_with(cx, |page, cx| {
        let sidebar = page.sidebar.read(cx);
        let agent = sidebar.agent(id).unwrap().clone();
        let on = triggers_of(id, cx).is_some_and(|(all, own)| all.is_on(own, trigger));
        super::trigger_turns::hint(&agent, trigger, on, sidebar, cx).to_string()
    })
}

#[gpui::test]
fn the_machines_reviewer_asks_before_it_takes_this_computers_turn(cx: &mut TestAppContext) {
    let team = machine(Reach::Online, true, &[Trigger::CiFailed]);
    let (page, cx) = sheet(THERE, &[Trigger::PrUpdated], team, cx);
    assert_eq!(
        said(&page, THERE, Trigger::PrUpdated, cx),
        "No Checkout, quem faz hoje é o Revisor deste Mac.".replace(
            "deste Mac",
            if cfg!(target_os = "macos") {
                "deste Mac"
            } else {
                "deste computador"
            }
        )
    );
    assert_eq!(
        said(&page, THERE, Trigger::CiFailed, cx),
        "Vale nas tarefas da VPS."
    );
    // Asked, and nothing changes until the answer.
    click("agent-trigger-prUpdated", cx);
    assert!(cx.debug_bounds("agent-trigger-pass").is_some());
    assert!(!on(THERE, Trigger::PrUpdated, cx));
    click("agent-trigger-pass-no", cx);
    assert!(cx.debug_bounds("agent-trigger-pass").is_none());
    assert!(!on(THERE, Trigger::PrUpdated, cx));

    let (port, desktop) = fake_desktop_routes(vec![(ROUTE, 200, "{}".into())]);
    page.update(cx, |page, _| page.api = Some(DesktopApi::new(port, "k")));
    click("agent-trigger-prUpdated", cx);
    click("agent-trigger-pass-yes", cx);
    assert!(desktop_done(&desktop, || cx.run_until_parked()));
    cx.run_until_parked();
    assert_eq!(
        desktop.join().unwrap()[0].1,
        r#"{"kind":"switch","trigger":"prUpdated","on":true}"#
    );
    assert!(on(THERE, Trigger::PrUpdated, cx));
    // This computer's stays on for what only it has, and gives way there.
    assert!(on(HERE, Trigger::PrUpdated, cx));
    assert_eq!(
        said(&page, THERE, Trigger::PrUpdated, cx),
        "Vale em Checkout e Site."
    );
    page.read_with(cx, |page, cx| {
        let sidebar = page.sidebar.read(cx);
        let held = |repository| {
            let agent = sidebar.answered_on_a_machine(Trigger::PrUpdated, repository, cx);
            agent.map(|agent| agent.id.clone())
        };
        assert_eq!(held("Acme/Checkout").as_deref(), Some(THERE));
        assert_eq!(held("acme/other"), None);
    });
}

#[gpui::test]
fn this_computer_takes_a_repository_after_the_machine_stops(cx: &mut TestAppContext) {
    let team = machine(Reach::Online, true, &[Trigger::ReviewRequested]);
    let (page, cx) = sheet(HERE, &[], team, cx);
    assert!(
        said(&page, HERE, Trigger::ReviewRequested, cx)
            .ends_with("No Checkout, quem faz hoje é o Revisor da VPS.")
    );
    // The machine refuses: nothing changes on either.
    let (port, desktop) = fake_desktop_routes(vec![(ROUTE, 500, "{}".into())]);
    page.update(cx, |page, _| page.api = Some(DesktopApi::new(port, "k")));
    click("agent-trigger-reviewRequested", cx);
    click("agent-trigger-pass-yes", cx);
    assert!(desktop_done(&desktop, || cx.run_until_parked()));
    cx.run_until_parked();
    assert!(!on(HERE, Trigger::ReviewRequested, cx));
    assert!(
        said(&page, HERE, Trigger::ReviewRequested, cx).ends_with("é o Revisor da VPS."),
        "the machine still has it"
    );

    let (port, desktop) = fake_desktop_routes(vec![(ROUTE, 200, "{}".into())]);
    page.update(cx, |page, _| page.api = Some(DesktopApi::new(port, "k")));
    click("agent-trigger-reviewRequested", cx);
    click("agent-trigger-pass-yes", cx);
    assert!(desktop_done(&desktop, || cx.run_until_parked()));
    cx.run_until_parked();
    assert_eq!(
        desktop.join().unwrap()[0].1,
        r#"{"kind":"handOver","trigger":"reviewRequested","repositories":["acme/checkout"],"over":true}"#
    );
    assert!(on(HERE, Trigger::ReviewRequested, cx));
    // The machine keeps what only it has.
    assert!(on(THERE, Trigger::ReviewRequested, cx));
    assert!(
        said(&page, THERE, Trigger::ReviewRequested, cx).starts_with("Vale em Site. No Checkout")
    );

    // Off here: the machine does it again.
    let (port, desktop) = fake_desktop_routes(vec![(ROUTE, 200, "{}".into())]);
    page.update(cx, |page, _| page.api = Some(DesktopApi::new(port, "k")));
    click("agent-trigger-reviewRequested", cx);
    assert!(desktop_done(&desktop, || cx.run_until_parked()));
    cx.run_until_parked();
    assert!(desktop.join().unwrap()[0].1.contains(r#""over":false"#));
    assert_eq!(
        said(&page, THERE, Trigger::ReviewRequested, cx),
        "Vale em Checkout e Site."
    );
}

#[gpui::test]
fn away_its_last_reading_counts_and_an_older_one_takes_nothing(cx: &mut TestAppContext) {
    let team = machine(Reach::Away, true, &[Trigger::PrUpdated]);
    let (page, cx) = sheet(HERE, &[Trigger::PrUpdated], team, cx);
    assert!(
        said(&page, HERE, Trigger::PrUpdated, cx)
            .ends_with("VPS Exemplo está fora do ar: vale a última leitura.")
    );
    // One whose DCC does not review by itself never has the turn.
    page.update(cx, |page, cx| {
        page.sidebar.update(cx, |sidebar, cx| {
            let data = SidebarData {
                agents: vec![reviewer(HERE)],
                machine_teams: vec![machine(Reach::Online, false, &[Trigger::PrUpdated])],
                repository_places: places(),
                ..SidebarData::default()
            };
            sidebar.apply_for_tests(data, cx)
        });
    });
    cx.run_until_parked();
    page.read_with(cx, |page, cx| {
        let sidebar = page.sidebar.read(cx);
        let held = sidebar.answered_on_a_machine(Trigger::PrUpdated, "acme/checkout", cx);
        assert!(held.is_none());
        assert_eq!(
            triggers_for(sidebar.agent(THERE).unwrap(), cx),
            [Trigger::CiFailed, Trigger::ReviewReceived]
        );
    });
}

#[gpui::test]
fn a_machines_grant_is_written_there_with_its_own_projects(cx: &mut TestAppContext) {
    let team = machine(Reach::Online, true, &[]);
    let (page, cx) = sheet(THERE, &[], team, cx);
    let (port, desktop) =
        fake_desktop_routes(vec![(ROUTE, 200, "{}".into()), (ROUTE, 200, "{}".into())]);
    page.update(cx, |page, cx| {
        page.api = Some(DesktopApi::new(port, "k"));
        page.set_sheet_view(SheetView::AutoSend, cx);
    });
    cx.run_until_parked();
    click("agent-auto-send-deliver-1", cx);
    // Its two projects, by their ids there.
    assert!(cx.debug_bounds("agent-auto-send-deliver-place-1").is_some());
    click("agent-auto-send-deliver-place-0", cx);
    assert!(desktop_done(&desktop, || cx.run_until_parked()));
    let sent: Vec<String> = desktop
        .join()
        .unwrap()
        .into_iter()
        .map(|call| call.1)
        .collect();
    assert!(sent.contains(&r#"{"kind":"deliver","on":true}"#.to_string()));
    assert!(
        sent.contains(&r#"{"kind":"deliverIn","projectId":"vps-checkout","on":true}"#.to_string())
    );
    cx.update(|_, cx| {
        assert!(!cx.global::<AgentTriggers>().deliver_on(HERE), "only there");
    });
}
