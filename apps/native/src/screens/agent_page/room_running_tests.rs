//! What goes on now, headlessly: an agent at work in a task shows under the
//! team's conversation, wherever it was called from; a task it opened from
//! its conversation runs there and ends in that conversation, not as a card.

use gpui::{AppContext, TestAppContext, WindowAppearance};

use super::AgentPage;
use crate::data::agents::{AgentRecord, AgentSession, AgentState};
use crate::data::loader::SidebarData;
use crate::data::tasks::TaskSummary;
use crate::screens::composer::Composer;
use crate::screens::sidebar::Sidebar;
use crate::theme::{Theme, ThemePreference};

fn revisor() -> AgentRecord {
    AgentRecord {
        id: "rev".into(),
        name: "Revisor".into(),
        preset: Some("reviewer".into()),
        avatar: dcc_core::domain::agent_proposal::mascot_for("Revisor"),
        provider_id: Some("claude_code".into()),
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
        // Called by the CI trigger into the task's own conversation.
        sessions: vec![AgentSession {
            session_id: "s-task".into(),
            workspace_id: "w-rastreio".into(),
            state: AgentState::Working,
            completed_at: None,
            project_id: "checkout".into(),
            title: None,
            updated_at: "2026-11-10T14:05:00Z".into(),
        }],
    }
}

#[gpui::test]
fn an_agent_at_work_in_a_task_shows_in_the_teams_conversation(cx: &mut TestAppContext) {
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
        AgentPage::new("rev".into(), sidebar, composer, cx)
    });
    cx.simulate_resize(gpui::size(gpui::px(1200.0), gpui::px(1400.0)));
    let mut task = TaskSummary::test("w-rastreio");
    task.name = "Código de rastreio".into();
    task.project_id = "checkout".into();
    page.update(cx, |page, cx| {
        page.sidebar.update(cx, |sidebar, cx| {
            sidebar.apply_for_tests(
                SidebarData {
                    agents: vec![revisor()],
                    tasks: vec![task],
                    projects: vec![crate::data::tasks::Project {
                        id: "r-checkout".into(),
                        root_path: "/p/vendeagora-app".into(),
                        display_name: "Checkout".into(),
                        icon: None,
                        color: None,
                        pinned_at: None,
                        project_id: "checkout".into(),
                        name: "vendeagora-app".into(),
                        base_branch: "main".into(),
                        missing: false,
                    }],
                    ..SidebarData::default()
                },
                cx,
            )
        });
        page.open_room(None, cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("room-at-work-0").is_some());
}

#[gpui::test]
fn a_task_opened_from_its_conversation_runs_in_the_team(cx: &mut TestAppContext) {
    use crate::data::activity::TaskActivity;
    use crate::data::task_agents::OpenedTask;
    use dcc_core::domain::attention::{AgentActivity, AgentActivityState};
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
    let mut task = TaskSummary::test("w-dominio");
    task.name = "Corrigir domínio principal".into();
    task.project_id = "checkout".into();
    task.root_path = "/p/vendeagora-app".into();
    // The Dev opened it from its own conversation.
    let mut dev = revisor();
    dev.id = "dev".into();
    dev.name = "Dev".into();
    dev.sessions = vec![AgentSession {
        session_id: "s-geral".into(),
        workspace_id: "w-home".into(),
        state: AgentState::Idle,
        completed_at: None,
        project_id: "dcc-agent-dev".into(),
        title: None,
        updated_at: "2026-11-10T15:39:00Z".into(),
    }];
    let activity = TaskActivity {
        activity: AgentActivity {
            state: AgentActivityState::Active,
            started_at: Some("2026-11-10T15:39:00Z".into()),
            completed_at: None,
            waiting_since: None,
            usage_limit: None,
        },
        last_interaction_at: None,
        waiting_session_ids: Vec::new(),
        running_session_ids: vec!["s-task".into()],
        completed_by_session: Vec::new(),
    };
    page.update(cx, |page, cx| {
        page.sidebar.update(cx, |sidebar, cx| {
            sidebar.apply_for_tests(
                SidebarData {
                    agents: vec![dev],
                    tasks: vec![task],
                    activities: [("w-dominio".to_string(), activity)].into(),
                    opened_tasks: [(
                        "w-dominio".to_string(),
                        OpenedTask {
                            agent_id: "dev".into(),
                            session_id: "s-geral".into(),
                            task_session_id: Some("s-task".into()),
                            continued: false,
                        },
                    )]
                    .into(),
                    projects: vec![crate::data::tasks::Project {
                        id: "r-checkout".into(),
                        root_path: "/p/vendeagora-app".into(),
                        display_name: "Checkout".into(),
                        icon: None,
                        color: None,
                        pinned_at: None,
                        project_id: "checkout".into(),
                        name: "vendeagora-app".into(),
                        base_branch: "main".into(),
                        missing: false,
                    }],
                    ..SidebarData::default()
                },
                cx,
            )
        });
        page.open_room(None, cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("room-running-0").is_some());
    // Its project by the task's folder: a project's row and its id differ.
    let room = page.read_with(cx, |page, _| page.room.as_ref().unwrap().0.clone());
    room.read_with(cx, |room, cx| {
        assert_eq!(room.project_name("w-dominio", cx), "Checkout")
    });
}

#[gpui::test]
fn a_task_opened_from_its_conversation_ends_there_not_as_a_card(cx: &mut TestAppContext) {
    use crate::data::activity::TaskActivity;
    use crate::data::task_agents::OpenedTask;
    use dcc_core::domain::attention::{AgentActivity, AgentActivityState};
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
    let mut task = TaskSummary::test("w-dominio");
    task.name = "Corrigir domínio principal".into();
    task.project_id = "checkout".into();
    // The Dev opened it from its own conversation.
    let mut dev = revisor();
    dev.id = "dev".into();
    dev.name = "Dev".into();
    dev.sessions = vec![AgentSession {
        session_id: "s-geral".into(),
        workspace_id: "w-home".into(),
        state: AgentState::Idle,
        completed_at: None,
        project_id: "dcc-agent-dev".into(),
        title: None,
        updated_at: "2026-11-10T15:39:00Z".into(),
    }];
    let activity = TaskActivity {
        activity: AgentActivity {
            state: AgentActivityState::Completed,
            started_at: Some("2026-11-10T15:39:00Z".into()),
            completed_at: Some(chrono::Utc::now().to_rfc3339()),
            waiting_since: None,
            usage_limit: None,
        },
        last_interaction_at: None,
        waiting_session_ids: Vec::new(),
        running_session_ids: Vec::new(),
        completed_by_session: vec![("s-task".into(), chrono::Utc::now().to_rfc3339())],
    };
    page.update(cx, |page, cx| {
        page.sidebar.update(cx, |sidebar, cx| {
            sidebar.apply_for_tests(
                SidebarData {
                    agents: vec![dev],
                    tasks: vec![task],
                    activities: [("w-dominio".to_string(), activity)].into(),
                    opened_tasks: [(
                        "w-dominio".to_string(),
                        OpenedTask {
                            agent_id: "dev".into(),
                            session_id: "s-geral".into(),
                            task_session_id: Some("s-task".into()),
                            continued: false,
                        },
                    )]
                    .into(),
                    projects: vec![crate::data::tasks::Project {
                        id: "r-checkout".into(),
                        root_path: "/p/vendeagora-app".into(),
                        display_name: "Checkout".into(),
                        icon: None,
                        color: None,
                        pinned_at: None,
                        project_id: "checkout".into(),
                        name: "vendeagora-app".into(),
                        base_branch: "main".into(),
                        missing: false,
                    }],
                    ..SidebarData::default()
                },
                cx,
            )
        });
        page.open_room(None, cx);
    });
    cx.run_until_parked();
    // Done: no longer running, and no card — its conversation carries the
    // report.
    assert!(cx.debug_bounds("room-running-0").is_none());
    assert!(cx.debug_bounds("room-card-0").is_none());
}
