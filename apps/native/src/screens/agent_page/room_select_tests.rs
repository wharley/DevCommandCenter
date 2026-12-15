//! The team's conversation and an agent's, headlessly: the team reads every
//! conversation of the agent, its "Conversa" tab the latest; the column has
//! the Coordinator on top, whose row opens the team's conversation.

use gpui::{AppContext, Modifiers, TestAppContext, WindowAppearance};

use super::{AgentPage, AgentPageEvent};
use crate::data::agents::{AgentRecord, AgentSession, AgentState};
use crate::data::loader::SidebarData;
use crate::screens::composer::Composer;
use crate::screens::sidebar::Sidebar;
use crate::theme::{Theme, ThemePreference};

fn session(id: &str) -> AgentSession {
    AgentSession {
        session_id: id.into(),
        workspace_id: "w-home".into(),
        state: AgentState::Idle,
        completed_at: None,
        project_id: "dcc-agent-dev".into(),
        title: None,
        updated_at: "2026-11-10T10:00:00Z".into(),
    }
}

fn dev() -> AgentRecord {
    AgentRecord {
        id: "dev".into(),
        name: "Dev".into(),
        preset: None,
        avatar: dcc_core::domain::agent::AgentAvatar {
            color: "purple".into(),
            arms: 2,
            eyes: "round".into(),
            shape: "robot".into(),
            accessory: "none".into(),
        },
        provider_id: Some("codex".into()),
        model: None,
        effort: None,
        kickoff_prompt: String::new(),
        role: "r".into(),
        offer_prompt: String::new(),
        extra_instructions: String::new(),
        projects: Vec::new(),
        monthly_token_limit: None,
        tool_access: Default::default(),
        auto_start_tasks: false,
        may_call: Vec::new(),
        account_id: None,
        paths: Vec::new(),
        skills: Vec::new(),
        sessions: vec![session("s-first"), session("s-later")],
    }
}

#[gpui::test]
fn the_team_reads_every_conversation_of_the_agent(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    let dir = tempfile::tempdir().unwrap();
    let seen = dir.path().join("seen.json");
    let (page, cx) = cx.add_window_view(move |window, cx| {
        let sidebar = cx.new(|cx| Sidebar::new(false, false, false, seen, cx));
        let composer = cx.new(|cx| Composer::new(window, cx));
        AgentPage::new("dev".into(), sidebar, composer, cx)
    });
    cx.simulate_resize(gpui::size(gpui::px(1200.0), gpui::px(1400.0)));
    page.update(cx, |page, cx| {
        page.sidebar.update(cx, |sidebar, cx| {
            sidebar.apply_for_tests(
                SidebarData {
                    agents: vec![dev()],
                    ..SidebarData::default()
                },
                cx,
            )
        });
        page.open_room(None, cx);
    });
    cx.run_until_parked();
    let room = page.update(cx, |page, _| page.room.as_ref().unwrap().0.clone());
    let shown = |cx: &mut gpui::VisualTestContext| {
        room.update(cx, |room, _| {
            room.feeds
                .iter()
                .map(|feed| feed.session_id.clone())
                .collect::<Vec<_>>()
        })
    };
    let mut both = shown(cx);
    both.sort();
    assert_eq!(both, ["s-first", "s-later"]);
    // The column lists no rooms.
    assert!(cx.debug_bounds("team-room-row").is_none());
    room.update(cx, |room, cx| {
        assert!(!room.placeholder_text(cx).is_empty());
    });
}

#[gpui::test]
fn the_agents_conversation_tab_reads_all_its_conversations(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    let dir = tempfile::tempdir().unwrap();
    let seen = dir.path().join("seen.json");
    let (page, cx) = cx.add_window_view(move |window, cx| {
        let sidebar = cx.new(|cx| Sidebar::new(false, false, false, seen, cx));
        let composer = cx.new(|cx| Composer::new(window, cx));
        AgentPage::new("dev".into(), sidebar, composer, cx)
    });
    cx.simulate_resize(gpui::size(gpui::px(1200.0), gpui::px(1400.0)));
    let dev = dev();
    page.update(cx, |page, cx| {
        page.sidebar.update(cx, |sidebar, cx| {
            sidebar.apply_for_tests(
                SidebarData {
                    agents: vec![dev],
                    ..SidebarData::default()
                },
                cx,
            )
        });
        page.show_conversation("dev".into(), cx);
    });
    cx.run_until_parked();
    let room = page.update(cx, |page, _| page.room.as_ref().unwrap().0.clone());
    let shown = |cx: &mut gpui::VisualTestContext| {
        room.update(cx, |room, _| {
            room.feeds
                .iter()
                .map(|feed| feed.session_id.clone())
                .collect::<Vec<_>>()
        })
    };
    assert!(cx.debug_bounds("agent-room-chips").is_none());
    let mut both = shown(cx);
    both.sort();
    assert_eq!(both, ["s-first", "s-later"]);
    // What is written there goes to it, not to the Coordinator.
    let placeholder = room.update(cx, |room, cx| room.placeholder_text(cx));
    assert_eq!(placeholder.as_ref(), "Escreva para o Dev");
}

#[gpui::test]
fn the_coordinator_leads_the_column_and_opens_the_teams_conversation(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    let dir = tempfile::tempdir().unwrap();
    let seen = dir.path().join("seen.json");
    let (page, cx) = cx.add_window_view(move |window, cx| {
        let sidebar = cx.new(|cx| Sidebar::new(false, false, false, seen, cx));
        let composer = cx.new(|cx| Composer::new(window, cx));
        AgentPage::new("dev".into(), sidebar, composer, cx)
    });
    cx.simulate_resize(gpui::size(gpui::px(1200.0), gpui::px(1400.0)));
    let mut coordinator = super::editor_role::blank_agent();
    coordinator.id = "dcc-guide".into();
    coordinator.name = "Coordenador".into();
    coordinator.preset = Some(dcc_core::domain::agent_guide::GUIDE_PRESET.into());
    page.update(cx, |page, cx| {
        page.sidebar.update(cx, |sidebar, cx| {
            sidebar.apply_for_tests(
                SidebarData {
                    // Listed after Dev; drawn first.
                    agents: vec![dev(), coordinator],
                    ..SidebarData::default()
                },
                cx,
            )
        });
        page.show_conversation("dev".into(), cx);
    });
    cx.run_until_parked();
    let dev_row = cx.debug_bounds("team-agent-0").unwrap();
    let coordinator_row = cx.debug_bounds("team-agent-1").unwrap();
    assert!(coordinator_row.origin.y < dev_row.origin.y);
    cx.simulate_click(coordinator_row.center(), Modifiers::none());
    cx.run_until_parked();
    page.update(cx, |page, cx| {
        assert!(page.room_open);
        let room = page.room.as_ref().unwrap().0.read(cx);
        assert_eq!(room.strip_agent(cx).unwrap().name, "Coordenador");
    });
    assert!(cx.debug_bounds("room-title").is_some());
    // What it runs on sits in the head, and its face opens its panel
    // beside the conversation; a second click closes it.
    assert!(cx.debug_bounds("room-runs-on").is_some());
    let face = cx.debug_bounds("room-coordinator-profile").unwrap();
    cx.simulate_click(face.center(), Modifiers::none());
    cx.run_until_parked();
    page.read_with(cx, |page, _| {
        assert!(page.info.open);
        assert!(page.room_open);
    });
    assert!(cx.debug_bounds("agent-info-name").is_some());
    let face = cx.debug_bounds("room-coordinator-profile").unwrap();
    cx.simulate_click(face.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("agent-info-name").is_none());

    // The column's foot is one line to the connectors (Synara 2.3); pause
    // and stop moved to the app's Agentes menu and each agent's menu.
    assert!(cx.debug_bounds("team-pause").is_none());
    assert!(cx.debug_bounds("team-stop-all").is_none());
    assert!(cx.debug_bounds("team-connectors-on").is_none());
    let opened = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = opened.clone();
    page.update(cx, |page, cx| {
        page.connectors_on = Some(2);
        cx.notify();
        cx.subscribe_self(move |_, event: &AgentPageEvent, _| {
            if matches!(event, AgentPageEvent::OpenConnectors) {
                seen.set(true);
            }
        })
        .detach();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("team-connectors-on").is_some());
    let line = cx.debug_bounds("team-connectors").unwrap();
    cx.simulate_click(line.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(opened.get());
}
