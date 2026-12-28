//! The team of a paired machine beside this computer's, headlessly. The
//! Coordinator has the same id on both, so each check is that one is never
//! taken for the other.

use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};

use super::agent_sheet::SheetView;
use super::room_tests::agent;
use super::team_hello::tests::page_with;
use super::trigger_turns_tests as turns;
use super::{AgentPage, AgentPageEvent};
use crate::data::agent_triggers::{AgentTriggers, Trigger};
use crate::data::agents::{AgentRecord, AgentSession, AgentState};
use crate::data::desktop_api::DesktopApi;
use crate::data::loader::SidebarData;
use crate::data::machine_lists::Reach;
use crate::data::machine_team::MachineTeam;
use crate::data::team_room::{HomeFeed, RoomLine, Speaker};
use crate::test_support::{desktop_done, fake_desktop_routes};
use dcc_core::domain::agent_conversation::home_project_id;
use dcc_core::domain::agent_guide::GUIDE_PRESET;
use dcc_server::team_care::TeamCare;

const VPS: &str = "vps";
const GUIDE: &str = "dcc-guide";
const THERE: &str = "dcc-guide@vps";

fn home(agent: &str, session: &str, state: AgentState) -> AgentSession {
    AgentSession {
        session_id: session.into(),
        workspace_id: format!("w-{session}"),
        state,
        completed_at: None,
        project_id: home_project_id(agent),
        title: None,
        updated_at: "2026-12-27T10:00:00Z".into(),
    }
}

fn guide(id: &str, name: &str, state: AgentState) -> AgentRecord {
    let session = if id == GUIDE { "s-mac" } else { "s-vps" };
    agent(id, name, GUIDE_PRESET, vec![home(id, session, state)])
}

fn team(reach: Reach, agents: Option<Vec<AgentRecord>>) -> MachineTeam {
    MachineTeam {
        machine: VPS.into(),
        name: "VPS Exemplo".into(),
        reach,
        read_at: (reach == Reach::Away)
            .then(|| (chrono::Utc::now() - chrono::Duration::minutes(12)).to_rfc3339()),
        agents,
        care: Some(TeamCare::default()),
        ..MachineTeam::default()
    }
}

fn feed(page: &Entity<AgentPage>, team: MachineTeam, cx: &mut VisualTestContext) {
    page.update(cx, |page, cx| {
        page.arrival.hello_seen = true;
        page.sidebar.update(cx, |sidebar, cx| {
            sidebar.apply_for_tests(
                SidebarData {
                    agents: vec![guide(GUIDE, "Coordenador", AgentState::Idle)],
                    machine_teams: vec![team],
                    ..SidebarData::default()
                },
                cx,
            )
        });
        cx.notify();
    });
    cx.run_until_parked();
}

fn click(selector: &'static str, cx: &mut VisualTestContext) {
    let bounds = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

fn said(agent: &str, session: &str, text: &str, at: &str) -> HomeFeed {
    let mut feed = HomeFeed::new(agent, session);
    feed.read_at = "2026-12-27T10:00:00Z".into();
    feed.lines = vec![RoomLine {
        key: format!("{session}-{at}"),
        agent_id: agent.into(),
        session_id: session.into(),
        speaker: Speaker::Person,
        text: text.into(),
        at: at.into(),
        receipt: None,
        tasks: Vec::new(),
        steps: Default::default(),
    }];
    feed
}

#[gpui::test]
fn each_computer_has_its_own_team_and_conversation(cx: &mut TestAppContext) {
    let here = vec![guide(GUIDE, "Coordenador", AgentState::Idle)];
    let (page, cx) = page_with(here, cx);
    assert!(
        cx.debug_bounds("team-computers").is_none(),
        "no machine, no filter"
    );
    assert!(cx.debug_bounds("room-computer").is_none());

    // It waits on the person there: the dot, while this computer shows.
    let there = vec![guide(THERE, "Coordenador", AgentState::NeedsYou)];
    feed(&page, team(Reach::Online, Some(there)), cx);
    assert!(cx.debug_bounds("team-computers").is_some());
    assert!(cx.debug_bounds("team-computer-dot-1").is_some());
    assert!(cx.debug_bounds("team-computer-dot-0").is_none());
    let mac = page.read_with(cx, |page, _| page.room.as_ref().unwrap().0.clone());
    mac.update(cx, |room, cx| {
        room.input
            .update(cx, |input, cx| input.set_text("rascunho do Mac", cx));
    });

    click("team-computer-1", cx);
    let vps = page.read_with(cx, |page, _| page.room.as_ref().unwrap().0.clone());
    assert_ne!(vps.entity_id(), mac.entity_id());
    vps.read_with(cx, |room, cx| {
        assert_eq!(room.strip_agent(cx).unwrap().id, THERE);
        assert_eq!(room.input.read(cx).text(), "");
        assert_eq!(
            room.placeholder_text(cx).as_ref(),
            "Escreva para o Coordenador da VPS · @ para chamar alguém"
        );
    });
    page.read_with(cx, |page, cx| {
        let shown = page.room_on_screen(cx).unwrap();
        assert!(shown.shows(THERE) && !shown.shows(GUIDE));
    });
    // Its agents are made and changed from here.
    assert!(cx.debug_bounds("team-new-agent").is_some());
    assert!(cx.debug_bounds("room-runs-on").is_some());
    assert!(cx.debug_bounds("room-machine-engine").is_none());

    // Back: the draft is where it was.
    click("team-computer-0", cx);
    page.read_with(cx, |page, cx| {
        let room = &page.room.as_ref().unwrap().0;
        assert_eq!(room.entity_id(), mac.entity_id());
        assert_eq!(room.read(cx).input.read(cx).text(), "rascunho do Mac");
    });
    assert!(cx.debug_bounds("team-new-agent").is_some());

    // Opening an agent goes to its computer.
    page.update(cx, |page, cx| page.show_conversation(THERE.into(), cx));
    cx.run_until_parked();
    page.read_with(cx, |page, _| {
        assert_eq!(page.place.as_deref(), Some(VPS));
    });
    // The machine is removed: this computer's team again.
    page.update(cx, |page, cx| {
        page.sidebar.update(cx, |sidebar, cx| {
            sidebar.apply_for_tests(
                SidebarData {
                    agents: vec![guide(GUIDE, "Coordenador", AgentState::Idle)],
                    ..SidebarData::default()
                },
                cx,
            )
        })
    });
    cx.run_until_parked();
    page.read_with(cx, |page, _| assert_eq!(page.place, None));
    assert!(cx.debug_bounds("team-computers").is_none());
}

#[gpui::test]
fn a_message_goes_to_the_machine_under_the_agents_own_id(cx: &mut TestAppContext) {
    let (page, cx) = page_with(vec![guide(GUIDE, "Coordenador", AgentState::Idle)], cx);
    let there = vec![guide(THERE, "Coordenador", AgentState::Working)];
    feed(&page, team(Reach::Online, Some(there)), cx);
    click("team-computer-1", cx);
    let (port, desktop) = fake_desktop_routes(vec![(
        "/api/v1/machines/vps/proxy/api/v1/mobile/room/messages",
        200,
        r#"{"sessionId":"s-vps","queuedId":"q-1"}"#.into(),
    )]);
    let room = page.read_with(cx, |page, _| page.room.as_ref().unwrap().0.clone());
    room.update(cx, |room, cx| {
        room.api = Some(DesktopApi::new(port, "k").on_machine(VPS));
        room.take(vec![said(THERE, "s-vps", "oi", "2026-12-27T09:00:00Z")]);
        room.input.update(cx, |input, cx| input.set_text("oi", cx));
        room.send(cx);
    });
    assert!(desktop_done(&desktop, || cx.run_until_parked()));
    let requests = desktop.join().unwrap();
    let body: serde_json::Value = serde_json::from_str(&requests[0].1).unwrap();
    assert_eq!(body, serde_json::json!({ "text": "oi", "agentId": GUIDE }));
    cx.run_until_parked();
    room.update(cx, |room, _| {
        // Queued behind the turn at work, and "oi" said before is not it.
        let queued = room.pending[0].queued.clone().unwrap();
        assert_eq!(queued.id.as_deref(), Some("q-1"));
        room.take(Vec::new());
        assert_eq!(room.pending.len(), 1);
        room.take(vec![said(THERE, "s-vps", "oi", "2026-12-27T10:05:00Z")]);
        assert!(room.pending.is_empty());
    });
}

#[gpui::test]
fn a_turn_is_passed_by_the_machine_once(cx: &mut TestAppContext) {
    let (page, cx) = page_with(vec![guide(GUIDE, "Coordenador", AgentState::Idle)], cx);
    let there = vec![guide(THERE, "Coordenador", AgentState::Idle)];
    feed(&page, team(Reach::Online, Some(there)), cx);
    click("team-computer-1", cx);
    let (port, desktop) = fake_desktop_routes(vec![(
        "/api/v1/machines/vps/proxy/api/v1/mobile/room/handoff",
        200,
        r#"{"alreadyPassed":true}"#.into(),
    )]);
    let room = page.read_with(cx, |page, _| page.room.as_ref().unwrap().0.clone());
    room.update(cx, |room, cx| {
        room.api = Some(DesktopApi::new(port, "k").on_machine(VPS));
        let to = guide(THERE, "Coordenador", AgentState::Idle);
        assert!(room.pass_on_machine(to, "↪ passa".into(), "s-vps:t-1".into(), cx));
        assert_eq!(room.pending.len(), 1);
    });
    assert!(desktop_done(&desktop, || cx.run_until_parked()));
    let requests = desktop.join().unwrap();
    let body: serde_json::Value = serde_json::from_str(&requests[0].1).unwrap();
    assert_eq!(
        body,
        serde_json::json!({ "key": "s-vps:t-1", "action": "pass" })
    );
    cx.run_until_parked();
    // DCC had passed it there: nothing waits here for a second one.
    room.read_with(cx, |room, _| assert!(room.pending.is_empty()));
}

#[gpui::test]
fn a_machine_away_keeps_its_last_reading_and_no_field(cx: &mut TestAppContext) {
    let (page, cx) = page_with(vec![guide(GUIDE, "Coordenador", AgentState::Idle)], cx);
    let there = || Some(vec![guide(THERE, "Coordenador", AgentState::NeedsYou)]);
    feed(&page, team(Reach::Online, there()), cx);
    click("team-computer-1", cx);
    let room = page.read_with(cx, |page, _| page.room.as_ref().unwrap().0.clone());
    room.update(cx, |room, _| {
        room.take(vec![said(THERE, "s-vps", "oi", "2026-12-27T09:00:00Z")])
    });
    assert!(cx.debug_bounds("room-input").is_some());

    feed(&page, team(Reach::Away, there()), cx);
    assert!(cx.debug_bounds("room-computer-card").is_some());
    assert!(cx.debug_bounds("room-input").is_none());
    assert!(cx.debug_bounds("team-computer-note").is_some());
    assert!(cx.debug_bounds("team-agent-0").is_some());
    assert!(cx.debug_bounds("room-said-0").is_some());
    // What waits there cannot be answered now: not in the rail's count.
    page.read_with(cx, |page, cx| {
        let sidebar = page.sidebar.read(cx);
        assert!(!sidebar.answers(THERE) && sidebar.answers(GUIDE));
    });
    let opened = std::rc::Rc::new(std::cell::Cell::new(false));
    let sink = opened.clone();
    page.update(cx, |_, cx| {
        cx.subscribe_self(move |_, event: &AgentPageEvent, _| {
            sink.set(matches!(event, AgentPageEvent::OpenMachines))
        })
        .detach()
    });
    room.update(cx, |_, cx| cx.emit(super::room::RoomEvent::OpenMachines));
    cx.run_until_parked();
    assert!(opened.get());

    // Not answering is never said to be an older DCC, and the other way.
    room.read_with(cx, |room, cx| assert!(!room.machine(cx).unwrap().is_old()));
    feed(&page, team(Reach::Online, None), cx);
    room.read_with(cx, |room, cx| assert!(room.machine(cx).unwrap().is_old()));
    assert!(cx.debug_bounds("room-computer-card").is_some());
    assert!(cx.debug_bounds("team-computer-note").is_none());
    assert!(cx.debug_bounds("room-empty").is_none());
    // Back: the field, and the conversation as it was.
    feed(&page, team(Reach::Online, there()), cx);
    assert!(cx.debug_bounds("room-computer-card").is_none());
    assert!(cx.debug_bounds("room-input").is_some());
}

#[gpui::test]
fn a_conversation_the_machine_did_not_answer_is_read_again(cx: &mut TestAppContext) {
    let (page, cx) = page_with(vec![guide(GUIDE, "Coordenador", AgentState::Idle)], cx);
    let there = Some(vec![guide(THERE, "Coordenador", AgentState::Idle)]);
    feed(&page, team(Reach::Online, there), cx);
    // Neither computer's database answers in a test: this one's
    // conversation counts as read, the machine's is still to be read.
    let mac = page.read_with(cx, |page, _| page.room.as_ref().unwrap().0.clone());
    mac.read_with(cx, |room, _| {
        assert_eq!(room.feeds[0].read_at, "2026-12-27T10:00:00Z")
    });
    click("team-computer-1", cx);
    let vps = page.read_with(cx, |page, _| page.room.as_ref().unwrap().0.clone());
    vps.read_with(cx, |room, _| assert!(room.feeds.is_empty()));
}

#[gpui::test]
fn the_foot_opens_the_connectors_of_the_computer_on_screen(cx: &mut TestAppContext) {
    let (page, cx) = page_with(vec![guide(GUIDE, "Coordenador", AgentState::Idle)], cx);
    let there = Some(vec![guide(THERE, "Coordenador", AgentState::Idle)]);
    feed(&page, team(Reach::Online, there), cx);
    let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = opened.clone();
    page.update(cx, |_, cx| {
        cx.subscribe_self(move |_, event: &AgentPageEvent, _| match event {
            AgentPageEvent::OpenConnectors => sink.borrow_mut().push("here".to_string()),
            AgentPageEvent::OpenMachineConnectors(machine) => {
                sink.borrow_mut().push(machine.clone())
            }
            _ => {}
        })
        .detach()
    });
    click("team-connectors", cx);
    click("team-computer-1", cx);
    click("team-connectors", cx);
    assert_eq!(*opened.borrow(), ["here", VPS]);
}

/// The team's screen drawn by Metal, saved to look at beside the mockup:
/// `DCC_TEAM_PICTURES=/folder cargo test team_pictures -- --ignored`.
#[test]
#[ignore = "renders with the GPU"]
fn team_pictures() {
    use gpui::{AppContext, WindowAppearance, px, size};

    use crate::data::task_place::{MachineTask, Machines, TaskPlace};
    use crate::data::tasks::{Project, TaskSummary};
    use crate::theme::{Theme, ThemePreference};

    let out = std::env::var("DCC_TEAM_PICTURES").expect("DCC_TEAM_PICTURES");
    const LONG: &str = "VPS Exemplo de Produção São Paulo";
    let named = |id: &str, name: &str, preset: &str, session: AgentSession| {
        let mut agent = agent(id, name, preset, vec![session]);
        agent.avatar = dcc_core::domain::agent_proposal::mascot_for(name);
        agent
    };
    for (shot, place, reach, name) in [
        ("lista", Some(VPS), Reach::Online, "VPS Exemplo"),
        ("ponto", None, Reach::Online, "VPS Exemplo"),
        ("fora", Some(VPS), Reach::Away, LONG),
        ("novo", Some(VPS), Reach::Online, "VPS Exemplo"),
        ("novo-longo", Some(VPS), Reach::Online, LONG),
        ("ficha", Some(VPS), Reach::Online, "VPS Exemplo"),
        ("gatilhos", Some(VPS), Reach::Online, "VPS Exemplo"),
        ("gatilhos-longo", Some(VPS), Reach::Online, LONG),
        ("sozinho", Some(VPS), Reach::Online, "VPS Exemplo"),
    ] {
        for dark in [false, true] {
            let mut cx = gpui::HeadlessAppContext::with_platform(
                std::sync::Arc::new(gpui_apple::AppleTextSystem::new()),
                std::sync::Arc::new(crate::assets::Assets),
                gpui_platform::current_headless_renderer,
            );
            cx.update(|cx| {
                cx.set_global(if dark {
                    Theme::new(ThemePreference::Dark, WindowAppearance::Dark)
                } else {
                    Theme::new(ThemePreference::Light, WindowAppearance::Light)
                });
                crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
                crate::ui::text_input::bind_keys(cx);
            });
            crate::data::machine_places::remember(&[crate::data::machines::Machine {
                id: VPS.into(),
                name: name.into(),
                connected: reach == Reach::Online,
                ..Default::default()
            }]);
            let in_task = |session: &str, state| AgentSession {
                workspace_id: "t-pix".into(),
                project_id: "checkout".into(),
                ..home("dev", session, state)
            };
            let there = vec![
                named(
                    THERE,
                    "Coordenador",
                    GUIDE_PRESET,
                    home(THERE, "s-vps", AgentState::Idle),
                ),
                named(
                    "dev@vps",
                    "Backend",
                    "",
                    in_task("s-task", AgentState::Working),
                ),
                named(
                    "rev@vps",
                    "Revisor",
                    "reviewer",
                    home("rev@vps", "s-rev", AgentState::NeedsYou),
                ),
            ];
            let here = vec![
                named(
                    GUIDE,
                    "Coordenador",
                    GUIDE_PRESET,
                    home(GUIDE, "s-mac", AgentState::Idle),
                ),
                named("mob", "Mobile", "", home("mob", "s-mob", AgentState::Idle)),
            ];
            let mut machine = team(reach, Some(there));
            machine.name = name.into();
            machine.projects = vec![("checkout".into(), "Checkout".into())];
            let turns = shot.starts_with("gatilhos") || shot == "sozinho";
            if turns {
                machine = turns::machine(reach, true, &[Trigger::CiFailed]);
                machine.name = name.into();
                let dir = tempfile::tempdir().unwrap();
                let mut here = AgentTriggers::load(dir.path().join("agent-triggers.json"));
                here.set("rev", Trigger::PrUpdated, true);
                cx.update(|cx| cx.set_global(here));
            }
            let here = match turns {
                true => vec![turns::reviewer("rev")],
                false => here,
            };
            let mut machines = vec![machine];
            if shot.starts_with("novo") {
                machines.push(MachineTeam {
                    machine: "casa".into(),
                    name: "Servidor de casa".into(),
                    ..team(Reach::Away, None)
                });
            }
            let data = SidebarData {
                agents: here,
                machine_teams: machines,
                projects: vec![Project {
                    id: "r".into(),
                    root_path: "/checkout".into(),
                    display_name: "Checkout".into(),
                    icon: None,
                    color: None,
                    pinned_at: None,
                    project_id: "checkout".into(),
                    name: "Checkout".into(),
                    base_branch: "main".into(),
                    missing: false,
                }],
                tasks: vec![TaskSummary {
                    name: "Timeout do webhook do Pix".into(),
                    project_id: "checkout".into(),
                    root_path: "/checkout".into(),
                    branch: "pix-webhook-timeout".into(),
                    ..TaskSummary::test("t-pix")
                }],
                repository_places: if turns { turns::places() } else { Vec::new() },
                ..SidebarData::default()
            };
            let dir = tempfile::tempdir().unwrap();
            let seen = dir.path().join("seen.json");
            let height = if shot.starts_with("novo") || turns {
                1000.0
            } else {
                620.0
            };
            let window = cx
                .open_window(size(px(1000.0), px(height)), move |window, cx| {
                    let sidebar = cx.new(|cx| {
                        crate::screens::sidebar::Sidebar::new(false, false, false, seen, cx)
                    });
                    let composer = cx.new(|cx| crate::screens::composer::Composer::new(window, cx));
                    cx.new(|cx| AgentPage::new(GUIDE.into(), sidebar, composer, cx))
                })
                .unwrap();
            cx.run_until_parked();
            // After the sidebar's first read, which knows of no machine.
            TaskPlace::remember_machines(Machines {
                tasks: [(
                    "t-pix".to_string(),
                    MachineTask {
                        machine: VPS.into(),
                        project_here: None,
                    },
                )]
                .into(),
                ..Machines::default()
            });
            cx.update(|cx| {
                window.update(cx, |page, _, cx| {
                    page.sidebar
                        .update(cx, |sidebar, cx| sidebar.apply_for_tests(data, cx));
                    page.open_team(place.map(str::to_string), cx);
                })
            })
            .unwrap();
            cx.update_window(window.into(), |_, window, _| window.refresh())
                .unwrap();
            cx.run_until_parked();
            cx.update(|cx| {
                window.update(cx, |page, _, cx| {
                    let room = page.room.as_ref().unwrap().0.clone();
                    room.update(cx, |room, cx| {
                        let (agent, session) = match place {
                            Some(_) => (THERE, "s-vps"),
                            None => (GUIDE, "s-mac"),
                        };
                        let ask = "O webhook do Pix está dando timeout em produção. Corrige?";
                        let mut read = said(agent, session, ask, "2026-12-27T13:02:00Z");
                        let mut answer = read.lines[0].clone();
                        answer.key = "a".into();
                        answer.speaker = Speaker::Agent;
                        answer.text = "Passei para o **Backend**, que já está nisso na VPS.".into();
                        answer.at = "2026-12-27T13:03:00Z".into();
                        read.lines.push(answer);
                        room.take(vec![read]);
                        cx.notify();
                    })
                })
            })
            .unwrap();
            for _ in 0..2 {
                cx.update_window(window.into(), |_, window, _| window.refresh())
                    .unwrap();
                cx.run_until_parked();
            }
            if shot.starts_with("novo") || shot == "ficha" {
                cx.update_window(window.into(), |_, window, cx| {
                    window.root::<AgentPage>().flatten().unwrap().update(
                        cx,
                        |page, cx| match shot {
                            "ficha" => page.open_sheet("dev@vps".into(), window, cx),
                            _ => page.open_new_agent(window, cx),
                        },
                    );
                    window.refresh();
                })
                .unwrap();
                cx.run_until_parked();
                cx.update_window(window.into(), |_, window, _| window.refresh())
                    .unwrap();
                cx.run_until_parked();
            }
            if turns {
                let view = match shot {
                    "sozinho" => SheetView::AutoSend,
                    _ => SheetView::Triggers,
                };
                cx.update_window(window.into(), |_, window, cx| {
                    window
                        .root::<AgentPage>()
                        .flatten()
                        .unwrap()
                        .update(cx, |page, cx| {
                            page.open_sheet_on("rev@vps".into(), view, window, cx);
                            let agent = page.sidebar.read(cx).agent("rev@vps").unwrap().clone();
                            if view == SheetView::Triggers {
                                page.switch_trigger(&agent, Trigger::PrUpdated, true, cx);
                            }
                        });
                    window.refresh();
                })
                .unwrap();
                cx.run_until_parked();
                cx.update_window(window.into(), |_, window, _| window.refresh())
                    .unwrap();
                cx.run_until_parked();
            }
            let theme = if dark { "escuro" } else { "claro" };
            cx.capture_screenshot(window.into())
                .unwrap()
                .save(format!("{out}/{shot}-{theme}.png"))
                .unwrap();
        }
    }
}
