//! The rail: a count on each place for what waits there, open or folded.

use gpui::{TestAppContext, WindowAppearance};

use super::Sidebar;
use crate::data::loader::SidebarData;
use crate::data::tasks::{TaskStatus, TaskSummary};
use crate::theme::{Theme, ThemePreference};

#[gpui::test]
fn tasks_count_only_the_tasks_that_need_the_person(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
    });
    let dir = tempfile::tempdir().unwrap();
    let seen = dir.path().join("seen.json");
    let (sidebar, cx) = cx.add_window_view(|_, cx| Sidebar::new(true, false, false, seen, cx));
    let count = |sidebar: &gpui::Entity<Sidebar>, cx: &mut gpui::VisualTestContext| {
        sidebar.read_with(cx, |sidebar, cx| sidebar.area_count(super::Area::Tasks, cx))
    };
    // A worktree still being prepared waits on the person; a ready one does not.
    let mut waiting = TaskSummary::test("w-setup");
    waiting.status = TaskStatus::SetupPending;
    waiting.worktree_path = Some("/wt".into());
    let data = SidebarData {
        tasks: vec![waiting, TaskSummary::test("w-ready")],
        ..SidebarData::default()
    };
    sidebar.update(cx, |sidebar, cx| sidebar.apply_for_tests(data, cx));
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();

    assert!(
        cx.debug_bounds("rail-tasks-count").is_some(),
        "folded, still counted"
    );
    assert_eq!(count(&sidebar, cx).map(|(count, _)| count), Some(1));
}

/// Reviewed pull requests with news: a count on the rail's icon, open or
/// folded; none without news.
#[gpui::test]
fn pull_requests_with_news_are_counted_open_and_dotted_collapsed(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
    });
    let dir = tempfile::tempdir().unwrap();
    for collapsed in [false, true] {
        let seen = dir.path().join(format!("seen-{collapsed}.json"));
        let (sidebar, cx) =
            cx.add_window_view(|_, cx| Sidebar::new(collapsed, false, false, seen, cx));
        let mark = "rail-pull-requests-count";
        cx.run_until_parked();
        assert!(cx.debug_bounds(mark).is_none(), "{mark}: no news");
        sidebar.update(cx, |sidebar, cx| sidebar.set_pr_news(2, cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds(mark).is_some(), "{mark}");
    }
}

/// "Agentes" counts the agents that need the person (amber) or left a
/// result, on the rail's icon.
#[gpui::test]
fn agents_waiting_are_counted_beside_agentes(cx: &mut TestAppContext) {
    use crate::data::agents::{AgentRecord, AgentSession, AgentState};
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
    });
    let dir = tempfile::tempdir().unwrap();
    let agent = |id: &str, state: Option<AgentState>| AgentRecord {
        id: id.into(),
        name: id.into(),
        preset: None,
        avatar: dcc_core::domain::agent::AgentAvatar {
            color: "blue".into(),
            arms: 3,
            eyes: "round".into(),
            shape: "octopus".into(),
            accessory: "none".into(),
        },
        provider_id: None,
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
        sessions: state
            .map(|state| AgentSession {
                session_id: format!("s-{id}"),
                workspace_id: "w".into(),
                state,
                completed_at: None,
                project_id: "p".into(),
                title: None,
                updated_at: String::new(),
            })
            .into_iter()
            .collect(),
    };
    for collapsed in [false, true] {
        let seen = dir.path().join(format!("agents-{collapsed}.json"));
        let (sidebar, cx) =
            cx.add_window_view(|_, cx| Sidebar::new(collapsed, false, false, seen, cx));
        let data = SidebarData {
            agents: vec![
                agent("calm", None),
                agent("asks", Some(AgentState::NeedsYou)),
                agent("works", Some(AgentState::Working)),
            ],
            ..SidebarData::default()
        };
        sidebar.update(cx, |sidebar, cx| sidebar.apply_for_tests(data, cx));
        cx.run_until_parked();
        assert_eq!(
            sidebar.read_with(cx, |sidebar, cx| sidebar.agents_waiting(cx)),
            (1, true)
        );
        assert_eq!(
            sidebar.read_with(cx, |sidebar, _| sidebar.lead_agent()),
            Some("asks".to_string())
        );
        assert!(cx.debug_bounds("rail-agents-count").is_some());
    }
}

/// The rail drawn by Metal, saved to look at:
/// `DCC_RAIL_PICTURE=/tmp/x.png cargo test rail_picture -- --ignored`.
#[test]
#[ignore = "renders with the GPU"]
fn rail_picture() {
    use std::sync::Arc;

    use gpui::{AppContext, px, size};

    use crate::data::tasks::Project;

    let out = std::env::var("DCC_RAIL_PICTURE").expect("DCC_RAIL_PICTURE");
    let mut cx = gpui::HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::assets::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Dark, WindowAppearance::Dark));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
    });
    let project = |root: &str| Project {
        id: root.into(),
        root_path: root.into(),
        display_name: root.into(),
        icon: None,
        color: None,
        pinned_at: None,
        project_id: root.into(),
        name: root.into(),
        base_branch: "main".into(),
        missing: false,
    };
    let task = |id: &str, root: &str| {
        let mut task = TaskSummary::test(id);
        task.root_path = root.into();
        task
    };
    let mut waiting = task("w-setup", "/omnifast");
    waiting.status = TaskStatus::SetupPending;
    waiting.worktree_path = Some("/wt".into());
    let data = SidebarData {
        projects: vec![project("/omnifast"), project("/duo"), project("/dcc")],
        tasks: vec![
            task("w-one", "/omnifast"),
            waiting,
            task("w-duo", "/duo"),
            task("w-dcc", "/dcc"),
            task("w-loose", "/elsewhere"),
        ],
        ..SidebarData::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let seen = dir.path().join("seen.json");
    let window = cx
        .open_window(size(px(360.0), px(760.0)), |_, cx| {
            cx.new(|cx| Sidebar::new(false, false, false, seen, cx))
        })
        .unwrap();
    // After the first read, which finds no database here.
    cx.run_until_parked();
    cx.update(|cx| {
        window.update(cx, |sidebar, _, cx| {
            sidebar.apply_for_tests(data, cx);
            sidebar.state.selected_task_id = Some("w-one".into());
            sidebar.set_usage_rings(
                vec![
                    ring("claude", "Claude Code", 29.0),
                    zedy(52.0),
                    ring("codex", "Codex", 80.0),
                    ring("antigravity", "Antigravity", 0.0),
                ],
                cx,
            );
        })
    })
    .unwrap();
    cx.update_window(window.into(), |_, window, _| window.refresh())
        .unwrap();
    cx.run_until_parked();
    let image = cx.capture_screenshot(window.into()).unwrap();
    image.save(&out).unwrap();
}

/// A task an agent opened shows the agent's mascot on its row; the others
/// show only their project.
#[gpui::test]
fn a_task_shows_the_mascot_of_the_agent_it_belongs_to(cx: &mut TestAppContext) {
    use crate::data::agents::AgentRecord;
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
    });
    let dir = tempfile::tempdir().unwrap();
    let seen = dir.path().join("seen.json");
    let (sidebar, cx) = cx.add_window_view(|_, cx| Sidebar::new(false, false, false, seen, cx));
    let suporte = AgentRecord {
        id: "suporte".into(),
        name: "Suporte".into(),
        preset: None,
        avatar: dcc_core::domain::agent_proposal::mascot_for("Suporte"),
        provider_id: None,
        model: None,
        effort: None,
        kickoff_prompt: String::new(),
        role: String::new(),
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
        sessions: Vec::new(),
    };
    let data = SidebarData {
        tasks: vec![TaskSummary::test("w-campo"), TaskSummary::test("w-mine")],
        agents: vec![suporte],
        task_agents: [("w-campo".to_string(), "suporte".to_string())].into(),
        ..SidebarData::default()
    };
    sidebar.update(cx, |sidebar, cx| sidebar.apply_for_tests(data, cx));
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert!(cx.debug_bounds("task-agent-w-campo").is_some());
    assert!(cx.debug_bounds("task-agent-w-mine").is_none());
}

/// Tasks again, while on them, folds the panel; another place asks the shell
/// for its page; the settings places open at their section.
#[gpui::test]
fn the_rail_places_ask_for_their_page(cx: &mut TestAppContext) {
    use std::sync::{Arc, Mutex};

    use super::{Area, SidebarEvent};
    use crate::screens::settings::SectionId;
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
    });
    let dir = tempfile::tempdir().unwrap();
    let seen = dir.path().join("seen.json");
    let (sidebar, cx) = cx.add_window_view(|_, cx| Sidebar::new(false, false, false, seen, cx));
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&sidebar, move |_, event: &SidebarEvent, _| {
            sink.lock().unwrap().push(event.clone())
        })
        .detach()
    });
    let go = |area: Area, cx: &mut gpui::VisualTestContext| {
        sidebar.update(cx, |sidebar, cx| sidebar.go(area, cx));
        events.lock().unwrap().pop()
    };
    assert_eq!(go(Area::Tasks, cx), Some(SidebarEvent::ToggleCollapsed));
    assert_eq!(
        go(Area::Providers, cx),
        Some(SidebarEvent::OpenPlace(SectionId::Model))
    );
    sidebar.update(cx, |sidebar, cx| {
        sidebar.set_current_page(Some(super::NavPage::PullRequests), cx)
    });
    assert_eq!(go(Area::Tasks, cx), Some(SidebarEvent::ShowTasks));
    assert_eq!(go(Area::Agents, cx), Some(SidebarEvent::OpenAgents));
}

fn ring(provider: &str, label: &str, used: f64) -> super::UsageRing {
    super::UsageRing {
        provider: provider.into(),
        label: label.into(),
        account: None,
        account_label: None,
        window: dcc_core::domain::provider::ProviderUsageWindow {
            id: "five_hour".into(),
            used_percent: used,
            remaining_percent: 100.0 - used,
            resets_at: None,
            window_duration_minutes: Some(300),
            is_exhausted: false,
        },
    }
}

/// A second account of a provider: its own ring, named in the tip.
fn zedy(used: f64) -> super::UsageRing {
    let mut ring = ring("claude", "Claude Code", used);
    ring.account = Some("zedy".into());
    ring.account_label = Some("Zedy".into());
    ring
}

/// The plans' rings take Uso's place at the rail's foot once a provider
/// has said its plan; a click on one opens Uso.
#[gpui::test]
fn usage_rings_stand_for_uso_once_a_plan_is_known(cx: &mut TestAppContext) {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::Modifiers;

    use super::SidebarEvent;
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
    });
    let dir = tempfile::tempdir().unwrap();
    let seen = dir.path().join("seen.json");
    let (sidebar, cx) = cx.add_window_view(|_, cx| Sidebar::new(false, false, false, seen, cx));
    let events: Rc<RefCell<Vec<SidebarEvent>>> = Rc::default();
    let sink = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&sidebar, move |_, event: &SidebarEvent, _| {
            sink.borrow_mut().push(event.clone())
        })
        .detach()
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("rail-usage-claude-default").is_none(), "no plan yet");
    // One ring per account: the system login and Zedy each have theirs.
    sidebar.update(cx, |sidebar, cx| {
        sidebar.set_usage_rings(vec![ring("claude", "Claude Code", 62.0), zedy(52.0)], cx)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("rail-usage-claude-zedy").is_some());
    let bounds = cx.debug_bounds("rail-usage-claude-default").expect("the ring");
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(
        events
            .borrow()
            .iter()
            .any(|event| matches!(event, SidebarEvent::OpenUsage))
    );
}
