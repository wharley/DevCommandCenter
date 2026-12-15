//! The agent's page driven headlessly: its header and how to call it, its
//! conversations (a read result rests, a pick opens the task), the extra
//! instructions, the folded role, a person's agent with its own texts, and a
//! page for an agent that is gone.

use gpui::{AppContext, Modifiers, TestAppContext, WindowAppearance};

use super::{AgentPage, AgentPageEvent};
use crate::data::agents::{AgentRecord, AgentSession, AgentState};
use crate::data::loader::SidebarData;
use crate::screens::composer::Composer;
use crate::screens::sidebar::Sidebar;
use crate::theme::{Theme, ThemePreference};

/// The sheet of the agent on screen, on `view` (its triggers, routines or
/// memory open from the sheet's last rows).
pub(super) fn open_edit(
    page: &gpui::Entity<AgentPage>,
    view: super::agent_sheet::SheetView,
    cx: &mut gpui::VisualTestContext,
) {
    page.update_in(cx, |page, window, cx| {
        page.open_sheet_on(page.agent_id.clone(), view, window, cx)
    });
    cx.run_until_parked();
}

fn session(id: &str, task: &str, state: AgentState) -> AgentSession {
    AgentSession {
        session_id: id.into(),
        workspace_id: task.into(),
        state,
        completed_at: None,
        project_id: "p-1".into(),
        title: Some(format!("Conversa {id}")),
        updated_at: "2026-10-27T10:05:00Z".into(),
    }
}

fn agent(id: &str, preset: &str, sessions: Vec<AgentSession>) -> AgentRecord {
    AgentRecord {
        projects: Vec::new(),
        monthly_token_limit: None,
        tool_access: Default::default(),
        auto_start_tasks: false,
        may_call: Vec::new(),
        account_id: None,
        paths: Vec::new(),
        skills: Vec::new(),
        id: id.into(),
        name: "Revisor".into(),
        preset: Some(preset.into()),
        avatar: dcc_core::domain::agent::AgentAvatar {
            shape: "octopus".to_string(),
            accessory: "none".to_string(),
            color: "violet".into(),
            arms: 3,
            eyes: "round".into(),
        },
        provider_id: None,
        model: None,
        effort: None,
        kickoff_prompt: String::new(),
        role: "Revise o diff.".into(),
        offer_prompt: "Posso revisar essas mudanças?".into(),
        extra_instructions: "Seja breve.".into(),
        sessions,
    }
}

#[gpui::test]
fn the_page_shows_the_agent_and_opens_its_conversations(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    let dir = tempfile::tempdir().unwrap();
    let seen = dir.path().join("seen.json");
    let reviewer = agent(
        "a-1",
        "reviewer",
        vec![
            session("s-1", "w-1", AgentState::NeedsYou),
            session("s-2", "w-gone", AgentState::Idle),
        ],
    );
    let research = AgentRecord {
        id: "a-2".into(),
        name: "Pesquisa".into(),
        preset: None,
        extra_instructions: String::new(),
        ..agent(
            "a-2",
            "",
            vec![
                session("s-3", "w-2", AgentState::Idle),
                session("s-4", "w-1", AgentState::Idle),
            ],
        )
    };
    let (page, cx) = cx.add_window_view(move |window, cx| {
        let sidebar = cx.new(|cx| Sidebar::new(false, false, false, seen, cx));
        let composer = cx.new(|cx| Composer::new(window, cx));
        AgentPage::new("a-1".into(), sidebar, composer, cx)
    });
    // Tall enough for the whole page, the role at its end included.
    cx.simulate_resize(gpui::size(gpui::px(1100.0), gpui::px(2200.0)));
    // After the sidebar's own first read.
    cx.run_until_parked();
    page.update(cx, |page, cx| {
        page.sidebar.update(cx, |sidebar, cx| {
            sidebar.apply_for_tests(
                SidebarData {
                    agents: vec![reviewer, research],
                    ..SidebarData::default()
                },
                cx,
            )
        })
    });
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = events.clone();
    page.update(cx, |_, cx| {
        cx.subscribe_self(move |_, event: &AgentPageEvent, _| {
            if let AgentPageEvent::OpenSession {
                task_id,
                session_id,
            } = event
            {
                seen.borrow_mut().push(format!("{task_id} {session_id}"));
            }
        })
        .detach();
    });
    cx.run_until_parked();
    // The agent's conversation; its panel lists its work, read only.
    assert!(cx.debug_bounds("team-room").is_some());
    page.update(cx, |page, cx| page.toggle_info(cx));
    cx.run_until_parked();
    for selector in [
        "agent-info-name",
        "agent-info-activity",
        "agent-info-settings",
    ] {
        assert!(cx.debug_bounds(selector).is_some(), "{selector}");
    }
    assert!(cx.debug_bounds("agent-session-0").is_some());
    assert!(cx.debug_bounds("agent-session-1").is_some());
    let bounds = cx.debug_bounds("agent-session-0").unwrap();
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(events.borrow().as_slice(), ["w-1 s-1"]);
    // A person's agent lists every task it was called in.
    page.update(cx, |page, cx| page.show("a-2".into(), cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("agent-session-0").is_some());
    assert!(cx.debug_bounds("agent-session-1").is_some());
    page.update(cx, |page, cx| page.show("gone".into(), cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("agent-page-missing").is_some());
    // "Novo agente" does not lean on the agent last on the page.
    page.update_in(cx, |page, window, cx| page.open_new_agent(window, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("agent-page-missing").is_none());
    assert!(cx.debug_bounds("agent-editor").is_some());
}

#[test]
fn dates_read_like_intl_medium() {
    let at = chrono::Local::now().with_timezone(&chrono::Local);
    let value = at.to_rfc3339();
    let pt = crate::data::time::medium_date_time(&value, false);
    assert!(pt.contains(" de "), "{pt}");
    let en = crate::data::time::medium_date_time(&value, true);
    assert!(en.ends_with("AM") || en.ends_with("PM"), "{en}");
    assert_eq!(crate::data::time::medium_date_time("nope", false), "nope");
}

#[gpui::test]
fn the_editor_saves_what_the_person_owns(cx: &mut TestAppContext) {
    use crate::test_support::fake_desktop_routes;
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    let dir = tempfile::tempdir().unwrap();
    let seen = dir.path().join("seen.json");
    let (port, desktop) = fake_desktop_routes(vec![
        ("/api/v1/agents/a-1", 200, r#"{"agent":{}}"#.into()),
        ("/api/v1/agents/a-3", 200, r#"{"agent":{}}"#.into()),
    ]);
    let (page, cx) = cx.add_window_view(move |window, cx| {
        let sidebar = cx.new(|cx| Sidebar::new(false, false, false, seen, cx));
        let composer = cx.new(|cx| Composer::new(window, cx));
        AgentPage::new("a-1".into(), sidebar, composer, cx)
    });
    // Tall enough for the whole editor.
    cx.simulate_resize(gpui::size(gpui::px(1100.0), gpui::px(2000.0)));
    cx.run_until_parked();
    let qa = AgentRecord {
        name: "QA".into(),
        preset: None,
        ..agent("a-3", "", Vec::new())
    };
    page.update(cx, |page, cx| {
        page.sidebar.update(cx, |sidebar, cx| {
            sidebar.apply_for_tests(
                SidebarData {
                    agents: vec![agent("a-1", "reviewer", Vec::new()), qa],
                    projects: vec![
                        super::memory_tests::project("p-loja", "Checkout"),
                        super::memory_tests::project("p-site", "Site"),
                    ],
                    ..SidebarData::default()
                },
                cx,
            )
        })
    });
    cx.run_until_parked();
    page.update_in(cx, |page, window, cx| {
        page.open_sheet(page.agent_id.clone(), window, cx)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("agent-editor").is_some());
    // A sheet over the conversation, Synara's flat list: no sections, no
    // kickoff, no offer switch.
    assert!(cx.debug_bounds("team-room").is_some());
    for row in [
        "agent-sheet-specialty",
        "agent-sheet-runs-on",
        "agent-sheet-new-work-row",
        "agent-sheet-access",
        "agent-sheet-more-0",
    ] {
        assert!(cx.debug_bounds(row).is_some(), "{row}");
    }
    assert!(cx.debug_bounds("agent-editor-offer").is_none());
    assert!(cx.debug_bounds("agent-editor-kickoff").is_none());
    // The Reviewer's role is DCC's.
    assert!(cx.debug_bounds("agent-editor-role").is_none());
    let editor = page.read_with(cx, |page, _| page.editor.as_ref().unwrap().0.clone());
    // The mascot is a shape and a color; nothing else to pick.
    for tile in ["agent-editor-color-orange", "agent-editor-shape-ghost"] {
        let bounds = cx.debug_bounds(tile).unwrap();
        cx.simulate_click(bounds.center(), Modifiers::none());
        cx.run_until_parked();
    }
    assert!(cx.debug_bounds("agent-editor-arms-4").is_none());
    assert!(cx.debug_bounds("agent-editor-accessory-cap").is_none());
    // Every project at first; picking one narrows it.
    assert!(cx.debug_bounds("agent-sheet-projects-row").is_some());
    editor.update(cx, |editor, _| {
        assert!(editor.projects.is_empty());
        editor.toggle_project("p-site");
        editor.toggle_project("p-loja");
        editor.toggle_project("p-site");
    });
    editor.update(cx, |editor, cx| {
        editor.api = Some(crate::data::desktop_api::DesktopApi::new(port, "k"));
        editor
            .name
            .update(cx, |input, cx| input.set_text(" Crítico ", cx));
        editor.set_execution(Some("codex".into()), None, None, cx);
        editor.offer = false;
        editor
            .paths
            .update(cx, |input, cx| input.set_text("apps/web/**, README.md", cx));
        editor.skill_options = vec![("tailwind".into(), String::new())];
        editor.toggle_skill("tailwind");
        editor.save(cx);
    });
    cx.run_until_parked();
    assert!(
        page.read_with(cx, |page, _| page.editor.is_none()),
        "closed after saving"
    );
    // A person's agent writes its role.
    page.update(cx, |page, cx| page.show("a-3".into(), cx));
    page.update_in(cx, |page, window, cx| {
        page.open_sheet(page.agent_id.clone(), window, cx)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("agent-editor-role").is_some());
    assert!(cx.debug_bounds("agent-sheet-specialty").is_some());
    // "Cancelar" closes it without saving.
    let cancel = cx.debug_bounds("agent-editor-cancel").unwrap();
    cx.simulate_click(cancel.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(page.read_with(cx, |page, _| page.editor.is_none()));
    assert!(cx.debug_bounds("agent-editor").is_none());
    page.update_in(cx, |page, window, cx| {
        page.open_sheet(page.agent_id.clone(), window, cx)
    });
    cx.run_until_parked();
    let editor = page.read_with(cx, |page, _| page.editor.as_ref().unwrap().0.clone());
    editor.update(cx, |editor, cx| {
        editor.api = Some(crate::data::desktop_api::DesktopApi::new(port, "k"));
        editor
            .role
            .update(cx, |area, cx| area.set_text("Teste o caminho mudado.", cx));
        editor.save(cx);
    });
    cx.run_until_parked();
    assert!(
        crate::test_support::desktop_done(&desktop, || cx.run_until_parked()),
        "the desktop never got the call"
    );
    let seen = desktop.join().unwrap();
    let body: serde_json::Value = serde_json::from_str(&seen[0].1).unwrap();
    assert_eq!(body["name"], "Crítico");
    assert_eq!(body["avatar"]["color"], "orange");
    assert_eq!(body["avatar"]["shape"], "ghost");
    assert_eq!(body["providerId"], "codex");
    assert_eq!(body["projects"], serde_json::json!(["p-loja"]));
    assert_eq!(body["offerPrompt"], "");
    assert_eq!(body["role"], "Revise o diff.");
    assert_eq!(body["extraInstructions"], "Seja breve.");
    assert_eq!(
        body["paths"],
        serde_json::json!(["apps/web/**", "README.md"])
    );
    assert_eq!(body["skills"], serde_json::json!(["tailwind"]));
    let body: serde_json::Value = serde_json::from_str(&seen[1].1).unwrap();
    assert_eq!(body["role"], "Teste o caminho mudado.");
}

#[test]
fn weekday_times_read_like_intl() {
    let value = chrono::Local::now().to_rfc3339();
    let pt = crate::data::time::weekday_time(&value, false);
    assert!(pt.contains(".,"), "{pt}");
    let en = crate::data::time::weekday_time(&value, true);
    assert!(en.ends_with("AM") || en.ends_with("PM"), "{en}");
}

#[gpui::test]
fn the_reviewers_pull_request_reviews_show_and_open(cx: &mut TestAppContext) {
    use crate::data::pr_review_jobs::PrReviewJobs;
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
        AgentPage::new("a-1".into(), sidebar, composer, cx)
    });
    // Tall enough for the reviews below the wakes.
    cx.simulate_resize(gpui::size(gpui::px(1100.0), gpui::px(2400.0)));
    cx.run_until_parked();
    page.update(cx, |page, cx| {
        page.sidebar.update(cx, |sidebar, cx| {
            sidebar.apply_for_tests(
                SidebarData {
                    agents: vec![agent("a-1", "reviewer", Vec::new())],
                    ..SidebarData::default()
                },
                cx,
            )
        })
    });
    cx.update(|_, cx| {
        PrReviewJobs::start(cx, "pr-7", "acme/app#7".into(), "Fix login".into());
    });
    cx.run_until_parked();
    let state = page.read_with(cx, |page, cx| {
        page.sidebar.read(cx).agent_page("a-1").unwrap().state
    });
    assert_eq!(state, AgentState::Working, "a review running counts");
    // Its reviews are rows in its panel.
    page.update(cx, |page, cx| page.toggle_info(cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("agent-pr-review-0").is_some());
    cx.update(|_, cx| PrReviewJobs::finish(cx, "pr-7", Ok("{}".into())));
    cx.run_until_parked();
    let state = page.read_with(cx, |page, cx| {
        page.sidebar.read(cx).agent_page("a-1").unwrap().state
    });
    assert_eq!(state, AgentState::Done, "its answer is unread");
    let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = opened.clone();
    page.update(cx, |_, cx| {
        cx.subscribe_self(move |_, event: &AgentPageEvent, _| {
            if let AgentPageEvent::OpenPullRequest(id) = event {
                sink.borrow_mut().push(id.clone());
            }
        })
        .detach();
    });
    let bounds = cx.debug_bounds("agent-pr-review-0").unwrap();
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(opened.borrow().as_slice(), ["pr-7"]);
}

#[gpui::test]
fn the_team_lists_the_agents_and_makes_a_new_one(cx: &mut TestAppContext) {
    use crate::test_support::fake_desktop_routes;
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    let dir = tempfile::tempdir().unwrap();
    let seen = dir.path().join("seen.json");
    let (port, desktop) = fake_desktop_routes(vec![(
        "/api/v1/agents",
        200,
        r#"{"agent":{"id":"a-new"}}"#.into(),
    )]);
    let (page, cx) = cx.add_window_view(move |window, cx| {
        let sidebar = cx.new(|cx| Sidebar::new(false, false, false, seen, cx));
        let composer = cx.new(|cx| Composer::new(window, cx));
        AgentPage::new("a-1".into(), sidebar, composer, cx)
    });
    cx.simulate_resize(gpui::size(gpui::px(1100.0), gpui::px(2000.0)));
    cx.run_until_parked();
    let research = AgentRecord {
        name: "Pesquisa".into(),
        preset: None,
        ..agent("a-2", "", Vec::new())
    };
    page.update(cx, |page, cx| {
        page.sidebar.update(cx, |sidebar, cx| {
            sidebar.apply_for_tests(
                SidebarData {
                    agents: vec![agent("a-1", "reviewer", Vec::new()), research],
                    ..SidebarData::default()
                },
                cx,
            )
        })
    });
    cx.run_until_parked();
    // The team down the left; a pick shows that agent's page.
    assert!(cx.debug_bounds("team-column").is_some());
    assert!(cx.debug_bounds("team-agent-1").is_some());
    let research = cx.debug_bounds("team-agent-1").unwrap();
    cx.simulate_click(research.center(), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |page, _| page.agent_id.clone()), "a-2");

    // "Novo agente": one blank sheet, "Usar um modelo" beside the title.
    let new_agent = cx.debug_bounds("team-new-agent").unwrap();
    cx.simulate_click(new_agent.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("agent-editor").is_some());
    assert!(cx.debug_bounds("agent-editor-progress").is_none());
    assert!(cx.debug_bounds("agent-editor-templates-button").is_some());
    assert!(cx.debug_bounds("agent-editor-role").is_some());
    assert!(cx.debug_bounds("agent-sheet-projects-row").is_some());
    assert!(cx.debug_bounds("agent-sheet-runs-on").is_some());
    assert!(cx.debug_bounds("agent-editor-kickoff").is_none());
    let editor = page.read_with(cx, |page, _| page.editor.as_ref().unwrap().0.clone());
    let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
        let at = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector}"));
        cx.simulate_click(at.center(), Modifiers::none());
        cx.run_until_parked();
    };
    // "Criar" with nothing: it says what is missing, by the field (Synara
    // #2661), and sends nothing.
    click(cx, "agent-editor-save");
    editor.read_with(cx, |editor, cx| {
        assert!(editor.tried);
        assert_eq!(
            editor.missing(cx),
            [
                super::editor_role::Missing::Name,
                super::editor_role::Missing::Projects
            ]
        );
    });
    assert!(cx.debug_bounds("agent-editor-foot-hint").is_some());
    // A template fills what the person left alone; "Em branco" takes back
    // only what it put.
    editor.update(cx, |editor, cx| {
        editor.apply_template(Some("qa"), cx);
        assert_eq!(editor.template, Some("qa"));
        assert_eq!(editor.name.read(cx).text(), "QA");
        assert_eq!(
            editor.role.read(cx).text(),
            "Testa e confere as mudanças, com prova"
        );
        assert!(editor.extra.read(cx).text().contains("never fix"));
        assert_eq!(editor.avatar.shape, "ghost");
        editor
            .name
            .update(cx, |input, cx| input.set_text("Checkout QA", cx));
        editor.apply_template(Some("backend"), cx);
        assert_eq!(editor.name.read(cx).text(), "Checkout QA");
        assert_eq!(
            editor.role.read(cx).text(),
            "Cuida de APIs, dados e serviços"
        );
        editor.apply_template(None, cx);
        assert_eq!(editor.name.read(cx).text(), "Checkout QA");
        assert!(editor.role.read(cx).text().is_empty());
        assert!(editor.extra.read(cx).text().is_empty());
        // Projects, engine and new work are never a template's.
        assert!(!editor.projects_chosen);
        assert!(!editor.auto_start_tasks);
    });
    cx.run_until_parked();
    // "Time de código": the members it would make, then back to one.
    editor.update(cx, |editor, cx| {
        editor.team = true;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("agent-editor-team-members").is_some());
    editor.update(cx, |editor, cx| editor.apply_template(Some("frontend"), cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("agent-editor-team-members").is_none());
    editor.update(cx, |editor, cx| {
        editor.apply_template(None, cx);
        editor.name.update(cx, |input, cx| input.set_text("QA", cx));
        editor
            .role
            .update(cx, |area, cx| area.set_text("Teste o caminho mudado.", cx));
        assert!(!editor.can_save(cx), "no project picked yet");
        editor.projects_chosen = true;
        assert!(editor.can_save(cx));
    });
    cx.run_until_parked();
    editor.update(cx, |editor, _| {
        editor.api = Some(crate::data::desktop_api::DesktopApi::new(port, "k"));
    });
    click(cx, "agent-editor-save");
    cx.run_until_parked();
    assert!(
        crate::test_support::desktop_done(&desktop, || cx.run_until_parked()),
        "the desktop never got the call"
    );
    let seen = desktop.join().unwrap();
    assert_eq!(seen[0].0, "POST /api/v1/agents");
    let body: serde_json::Value = serde_json::from_str(&seen[0].1).unwrap();
    assert_eq!(body["name"], "QA");
    assert_eq!(body["role"], "Teste o caminho mudado.");
    // What it may use starts at the default; "Editar" changes it.
    assert_eq!(body["monthlyTokenLimit"], serde_json::Value::Null);
    assert_eq!(body["autoStartTasks"], false);
    // Saved, the page goes to the new agent.
    page.read_with(cx, |page, _| {
        assert_eq!(page.agent_id, "a-new");
        assert!(page.editor.is_none());
    });
}

#[gpui::test]
fn the_agents_routines_list_and_open_a_new_one(cx: &mut TestAppContext) {
    use crate::data::routines::Routines;
    use dcc_core::domain::agent_routine::Routine;
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
        cx.set_global(Routines {
            list: vec![Routine {
                id: "r-1".into(),
                agent_id: "a-1".into(),
                days: vec![0, 2],
                hour: 9,
                minute: 0,
                prompt: "Resuma a semana".into(),
                enabled: true,
                proposed: false,
                last_run_at: None,
                created_at: chrono::Utc::now().to_rfc3339(),
            }],
        });
    });
    let dir = tempfile::tempdir().unwrap();
    let seen = dir.path().join("seen.json");
    let (page, cx) = cx.add_window_view(move |window, cx| {
        let sidebar = cx.new(|cx| Sidebar::new(false, false, false, seen, cx));
        let composer = cx.new(|cx| Composer::new(window, cx));
        AgentPage::new("a-1".into(), sidebar, composer, cx)
    });
    cx.simulate_resize(gpui::size(gpui::px(1100.0), gpui::px(5000.0)));
    page.update(cx, |page, cx| {
        page.sidebar.update(cx, |sidebar, cx| {
            sidebar.apply_for_tests(
                SidebarData {
                    agents: vec![agent("a-1", "reviewer", Vec::new())],
                    ..SidebarData::default()
                },
                cx,
            )
        })
    });
    cx.run_until_parked();
    open_edit(&page, super::agent_sheet::SheetView::Routines, cx);
    assert!(cx.debug_bounds("agent-routines").is_some());
    assert!(cx.debug_bounds("agent-routine-0").is_some());
    let new = cx.debug_bounds("agent-routine-new").unwrap();
    cx.simulate_click(new.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("agent-routine-form").is_some());
    // Monday is on by default (weekdays); a click takes it off.
    let monday = cx.debug_bounds("routine-day-0").unwrap();
    cx.simulate_click(monday.center(), Modifiers::none());
    cx.run_until_parked();
    page.read_with(cx, |page, _| {
        assert_eq!(page.routine_form.as_ref().unwrap().days, [1, 2, 3, 4]);
    });
    let cancel = cx.debug_bounds("agent-routine-cancel").unwrap();
    cx.simulate_click(cancel.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("agent-routine-form").is_none());
}

#[gpui::test]
fn the_coordinators_sheet_keeps_its_name_look_and_place(cx: &mut TestAppContext) {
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
        AgentPage::new("dcc-guide".into(), sidebar, composer, cx)
    });
    cx.simulate_resize(gpui::size(gpui::px(1100.0), gpui::px(1600.0)));
    page.update(cx, |page, cx| {
        page.sidebar.update(cx, |sidebar, cx| {
            sidebar.apply_for_tests(
                SidebarData {
                    agents: vec![AgentRecord {
                        name: "Coordenador".into(),
                        ..agent("dcc-guide", "guide", Vec::new())
                    }],
                    ..SidebarData::default()
                },
                cx,
            )
        })
    });
    cx.run_until_parked();
    page.update_in(cx, |page, window, cx| {
        page.open_sheet("dcc-guide".into(), window, cx)
    });
    cx.run_until_parked();
    // Only how it runs, may start, may use and what it is told.
    assert!(cx.debug_bounds("agent-sheet-locked").is_some());
    for row in [
        "agent-sheet-runs-on",
        "agent-sheet-access",
        "agent-editor-extra",
    ] {
        assert!(cx.debug_bounds(row).is_some(), "{row}");
    }
    for row in [
        "agent-editor-name",
        "agent-editor-role",
        "agent-sheet-specialty",
        "agent-editor-delete",
    ] {
        assert!(cx.debug_bounds(row).is_none(), "{row}");
    }
}
