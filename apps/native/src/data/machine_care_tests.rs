//! The same agent id on both computers in every read and every change.

use dcc_core::domain::agent_routine::Routine;
use dcc_core::domain::agent_watch::{AgentWatch, WatchTarget};
use dcc_server::team_care::TeamCare;
use dcc_tauri::agent_triggers::{AgentTriggers as Triggers, TriggerChange};
use gpui::TestAppContext;

use super::*;
use crate::test_support::{desktop_done, fake_desktop_routes};

const HERE: &str = "rev";
const THERE: &str = "rev@vps";

fn routine(id: &str) -> Routine {
    Routine {
        id: id.into(),
        agent_id: HERE.into(),
        days: vec![0],
        hour: 9,
        minute: 0,
        prompt: "o que travou?".into(),
        enabled: true,
        proposed: false,
        last_run_at: None,
        created_at: "2026-12-27T10:00:00Z".into(),
    }
}

fn care() -> TeamCare {
    let mut triggers = Triggers::from_value(serde_json::Value::Null);
    triggers.set(HERE, Trigger::CiFailed, true);
    TeamCare {
        routines: vec![routine("there")],
        triggers: triggers.to_value(),
        over_limit: vec![HERE.into()],
        ..TeamCare::default()
    }
}

fn team(care: TeamCare) -> MachineTeam {
    MachineTeam {
        machine: "vps".into(),
        name: "VPS Exemplo".into(),
        care: Some(marked("vps", care)),
        ..MachineTeam::default()
    }
}

fn set_up(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        cx.set_global(AgentTriggers::load(
            tempfile::tempdir().unwrap().path().join("triggers.json"),
        ));
        cx.set_global(Routines {
            list: vec![routine("here")],
        });
        cx.set_global(Watches::default());
        sync(&[team(care())], cx);
    });
}

fn on(agent: &str, trigger: Trigger, cx: &App) -> bool {
    triggers_of(agent, cx).is_some_and(|(triggers, id)| triggers.is_on(id, trigger))
}

#[gpui::test]
fn each_computers_agent_reads_its_own(cx: &mut TestAppContext) {
    set_up(cx);
    cx.update(|cx| {
        let ids = |agent| -> Vec<String> {
            let list = routines_of(agent, cx);
            list.into_iter().map(|routine| routine.id).collect()
        };
        assert_eq!(ids(HERE), ["here"]);
        assert_eq!(ids(THERE), ["there"]);
        assert!(on(THERE, Trigger::CiFailed, cx));
        assert!(!on(HERE, Trigger::CiFailed, cx));
        assert_eq!(of_machine("vps", cx).unwrap().over_limit, [THERE]);
        // One never paired is not mistaken for this computer.
        assert!(routines_of("rev@casa", cx).is_empty());
        assert!(!reachable(Some("casa"), cx) && reachable(None, cx));
    });
}

#[gpui::test]
fn a_change_goes_to_the_agents_computer_under_its_own_id(cx: &mut TestAppContext) {
    set_up(cx);
    let (port, desktop) = fake_desktop_routes(vec![(
        "/api/v1/machines/vps/proxy/api/v1/agents/rev/triggers",
        200,
        r#"{"ok":true}"#.into(),
    )]);
    let api = DesktopApi::new(port, "k");
    let change = TriggerChange::Switch {
        trigger: Trigger::ReviewReceived,
        on: true,
    };
    cx.update(|cx| {
        change_triggers(THERE, change.clone(), Some(api), cx);
        // At once, and only there.
        assert!(on(THERE, Trigger::ReviewReceived, cx));
        assert!(!on(HERE, Trigger::ReviewReceived, cx));
    });
    cx.run_until_parked();
    assert!(desktop_done(&desktop, || cx.run_until_parked()));
    assert_eq!(
        desktop.join().unwrap()[0].1,
        r#"{"kind":"switch","trigger":"reviewReceived","on":true}"#
    );
    cx.update(|cx| {
        // Read again and the same: what is on its way stays.
        sync(&[team(care())], cx);
        assert!(on(THERE, Trigger::ReviewReceived, cx));
        // This computer's asks nobody.
        change_triggers(HERE, change, None, cx);
        assert!(on(HERE, Trigger::ReviewReceived, cx));
    });
}

#[gpui::test]
fn a_change_refused_goes_back(cx: &mut TestAppContext) {
    set_up(cx);
    cx.update(|cx| {
        let off = TriggerChange::Switch {
            trigger: Trigger::CiFailed,
            on: false,
        };
        // No DCC to carry it.
        change_triggers(THERE, off, None, cx);
        assert!(on(THERE, Trigger::CiFailed, cx));
        show_routines(THERE, cx, Vec::clear);
        assert!(routines_of(THERE, cx).is_empty());
        run(THERE, None, cx, |_| Ok(()));
        assert_eq!(routines_of(THERE, cx).len(), 1);
    });
}

#[gpui::test]
fn a_machine_offers_the_triggers_its_dcc_watches(cx: &mut TestAppContext) {
    let agent = |id: &str| AgentRecord {
        id: id.into(),
        preset: Some(REVIEWER_PRESET.into()),
        ..crate::screens::agent_page::blank_agent()
    };
    set_up(cx);
    cx.update(|cx| {
        assert_eq!(triggers_for(&agent(HERE), cx), Trigger::ALL);
        assert_eq!(
            triggers_for(&agent(THERE), cx),
            [Trigger::CiFailed, Trigger::ReviewReceived]
        );
        // One that works with nobody at its window watches them all.
        let alone = TeamCare {
            works_alone: true,
            ..care()
        };
        sync(&[team(alone)], cx);
        assert_eq!(triggers_for(&agent(THERE), cx), Trigger::ALL);
    });
}

#[test]
fn what_a_card_is_about_goes_back_as_the_machine_said_it() {
    let watch = AgentWatch {
        id: "w".into(),
        agent_id: HERE.into(),
        session_id: "s".into(),
        target: WatchTarget::PrChecks {
            repository: "acme/shop".into(),
            number: 3,
        },
        note: String::new(),
        every_minutes: 5,
        created_at: String::new(),
        state: Default::default(),
    };
    let read = marked(
        "vps",
        TeamCare {
            watches: vec![watch],
            ..care()
        },
    );
    assert_eq!(read.watches[0].agent_id, THERE);
    assert_eq!(read.routines[0].agent_id, THERE);
}
