//! The conversation's header driven headlessly against a fake desktop:
//! its title and buttons, the terminal count, resume, the history with a
//! delegated child under its parent, closing a conversation whose turn
//! runs (asked first, the turn stopped, then closed), restoring one.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{Modifiers, TestAppContext, VisualTestContext, WindowAppearance};
use serde_json::Value;

use super::header::TerminalCounts;
use super::{ConversationEvent, ConversationView};
use crate::data::conversation::Conversation;
use crate::data::desktop_api::DesktopApi;
use crate::data::session_list::SessionRow;
use crate::test_support::fake_desktop_routes;
use crate::theme::{Theme, ThemePreference};

fn row(id: &str, state: &str, running: bool, archived: bool, depth: u8) -> SessionRow {
    SessionRow {
        id: id.into(),
        title: format!("Conversa {id}"),
        provider_id: "codex".into(),
        model: None,
        account_id: None,
        state: state.into(),
        turn_count: 2,
        running,
        archived,
        depth,
        updated_at: String::new(),
        created_at: String::new(),
    }
}

pub(super) fn data() -> Conversation {
    Conversation {
        task_id: "task".into(),
        session_id: Some("a".into()),
        provider_id: Some("codex".into()),
        workspace_name: Some("Pagamentos".into()),
        sessions: Arc::new(vec![
            row("a", "completed", false, false, 0),
            row("child", "active", true, false, 1),
            row("b", "active", false, false, 0),
            row("old", "completed", false, true, 0),
        ]),
        ..Conversation::default()
    }
}

pub(super) type Events = Rc<RefCell<Vec<&'static str>>>;

#[allow(clippy::type_complexity)]
pub(super) fn open<'a>(
    cx: &'a mut TestAppContext,
    routes: Vec<(&'static str, u16, String)>,
) -> (
    gpui::Entity<ConversationView>,
    &'a mut VisualTestContext,
    Events,
    std::thread::JoinHandle<Vec<(String, String)>>,
) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    let (port, server) = fake_desktop_routes(routes);
    let (view, cx) = cx.add_window_view(ConversationView::new);
    let events: Events = Rc::default();
    let sink = events.clone();
    view.update(cx, |view, cx| {
        view.composer.update(cx, |composer, _| {
            composer.endpoint = Some(DesktopApi::new(port, "k"));
        });
        view.task_id = Some("task".into());
        view.loading = false;
        view.apply(Rc::new(data()), cx);
        cx.subscribe(&cx.entity(), move |_, _, event: &ConversationEvent, _| {
            sink.borrow_mut().push(match event {
                ConversationEvent::OpenTerminal => "terminal",
                ConversationEvent::ToggleBrowser => "browser",
                ConversationEvent::OpenBrowserAt(_) => "browser-at",
                ConversationEvent::ToggleDevice => "device",
                ConversationEvent::OpenSessionSearch => "session-search",
                ConversationEvent::OpenInEditor(editor) => editor,
                ConversationEvent::ReviewDelegation { .. } => "delegation",
                ConversationEvent::OpenAgentRoom { .. } => "agent-room",
                ConversationEvent::OpenIssue(_) => "issue",
                ConversationEvent::ShowProblems { .. } => "problems",
                ConversationEvent::SeeChanges => "changes",
                ConversationEvent::ToggleFiles => "files",
            });
        })
        .detach();
    });
    cx.run_until_parked();
    (view, cx, events, server)
}

pub(super) fn click(cx: &mut VisualTestContext, selector: &'static str) {
    cx.run_until_parked();
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} on screen"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn the_buttons_reach_their_surfaces_and_resume(cx: &mut TestAppContext) {
    let (view, cx, events, server) =
        open(cx, vec![("/api/v1/sessions/a/resume", 200, "{}".into())]);
    let header = cx.debug_bounds("conversation-header").expect("the header");
    assert_eq!(
        header.size.height,
        gpui::px(super::header::HEIGHT),
        "the side panels' bars line up with it"
    );
    assert!(
        cx.debug_bounds("header-terminal-count").is_none(),
        "nothing running"
    );
    view.update(cx, |view, cx| {
        view.header.terminals = TerminalCounts {
            current: 1,
            total: 3,
        };
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("header-terminal-count").is_some());
    click(cx, "header-terminal");
    click(cx, "header-browser");
    assert_eq!(events.borrow().as_slice(), ["terminal", "browser"]);
    // The shown conversation completed: it can be resumed.
    click(cx, "header-resume");
    let requests = server.join().unwrap();
    assert_eq!(requests[0].0, "POST /api/v1/sessions/a/resume");
}

#[gpui::test]
fn a_running_conversation_is_asked_about_then_stopped_and_closed(cx: &mut TestAppContext) {
    let (view, cx, _, server) = open(
        cx,
        vec![
            ("/api/v1/sessions/child/abort", 200, "{}".into()),
            (
                "/api/v1/sessions/child/close",
                200,
                r#"{"sessionId":"child","deletedHistory":false,"archivedAt":"x"}"#.into(),
            ),
            ("/api/v1/sessions/old/restore", 200, "{}".into()),
        ],
    );
    click(cx, "header-history");
    // The child sits under its parent; the archived one apart.
    assert!(cx.debug_bounds("history-row-0").is_some());
    assert!(cx.debug_bounds("history-row-1").is_some());
    assert!(cx.debug_bounds("history-archived-3").is_some());
    click(cx, "history-close-1");
    let asked = cx.update(|_, cx| view.read(cx).header.pending_close.clone());
    let asked = asked.expect("asked first");
    assert!(asked.requires_abort && !asked.delete_history);
    click(cx, "close-session-confirm");
    assert!(cx.update(|_, cx| view.read(cx).header.pending_close.is_none()));
    click(cx, "header-history");
    click(cx, "history-archived-3");
    let requests = server.join().unwrap();
    let paths: Vec<&str> = requests.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "POST /api/v1/sessions/child/abort",
            "POST /api/v1/sessions/child/close",
            "POST /api/v1/sessions/old/restore",
        ]
    );
    let close: Value = serde_json::from_str(&requests[1].1).unwrap();
    assert_eq!(close["deleteHistory"], false, "it had turns: archived");
}

pub(super) fn rows_with(texts: &[&str]) -> Arc<Vec<dcc_core::domain::timeline::TimelineMessage>> {
    use dcc_core::domain::session::SessionEventRecord;
    let mut kinds = Vec::new();
    for (index, text) in texts.iter().enumerate() {
        kinds.push(serde_json::json!({ "type": "turn_started", "turnId": format!("t{index}"), "prompt": text }));
        kinds.push(serde_json::json!({ "type": "turn_completed", "turnId": format!("t{index}") }));
    }
    let records: Vec<SessionEventRecord> = kinds
        .into_iter()
        .enumerate()
        .map(|(index, kind)| {
            serde_json::from_value(serde_json::json!({
                "eventId": format!("evt-{index}"),
                "sessionId": "a",
                "sequence": index + 1,
                "occurredAt": format!("2026-05-01T12:00:{:02}Z", index),
                "kind": kind,
            }))
            .unwrap()
        })
        .collect();
    Arc::new(dcc_core::domain::timeline::project_session(&records, "a"))
}

#[gpui::test]
fn find_in_the_conversation_steps_through_its_hits(cx: &mut TestAppContext) {
    let (view, cx, _, _server) = open(cx, vec![("/never", 200, "{}".into())]);
    view.update(cx, |view, cx| {
        let mut next = data();
        next.rows = rows_with(&["corrija o checkout", "e o timeout", "checkout de novo"]);
        next.last_sequence = 6;
        view.apply(Rc::new(next), cx);
    });
    cx.run_until_parked();
    // The header's button opens the bar with its field focused (⌘F goes
    // through the shell).
    click(cx, "header-thread-find");
    assert!(cx.debug_bounds("thread-find-bar").is_some());
    cx.simulate_input("checkout");
    cx.run_until_parked();
    let focus = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|_, cx| view.read(cx).find_focus().map(str::to_string))
    };
    let first = focus(cx).expect("a hit");
    assert!(cx.debug_bounds("thread-find-focus").is_some(), "the ring");
    cx.simulate_keystrokes("enter");
    let second = focus(cx).expect("the next");
    assert_ne!(first, second);
    cx.simulate_keystrokes("shift-enter");
    assert_eq!(focus(cx), Some(first.clone()));
    cx.simulate_keystrokes("enter enter");
    assert_eq!(focus(cx), Some(first), "it wraps");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("thread-find-bar").is_none());
}

#[gpui::test]
fn the_delivery_controls_count_and_pick_a_step(cx: &mut TestAppContext) {
    use dcc_core::domain::execution_dock::{
        DockActionContext, DockChangeSummary, DockGitState, resolve_dock_actions,
        resolve_dock_status,
    };
    let (view, cx, events, _server) = open(cx, vec![("/never", 200, "{}".into())]);
    assert!(
        cx.debug_bounds("header-review-changes").is_none(),
        "no checkout, no delivery"
    );
    let summary = DockChangeSummary {
        files: 2,
        additions: 8,
        deletions: 3,
        has_remote: Some(true),
        ..DockChangeSummary::default()
    };
    let context = DockActionContext::from_summary(
        Some(dcc_core::domain::commit_mode::CommitMode::CommitAndPush),
        false,
        false,
        Some(&summary),
    );
    use crate::screens::conversation::header::delivery::DeliveryButtonsEvent;
    let buttons = cx.update(|_, cx| view.read(cx).delivery.clone());
    let sink = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&buttons, move |_, event: &DeliveryButtonsEvent, _| {
            sink.borrow_mut().push(match event {
                DeliveryButtonsEvent::ReviewChanges => "review-changes",
                DeliveryButtonsEvent::Run(_) => "run-delivery",
                DeliveryButtonsEvent::DeliverProjects => "deliver-projects",
                DeliveryButtonsEvent::AskReviewer(_) => "ask-reviewer",
            })
        })
        .detach();
    });
    buttons.update(cx, |buttons, cx| {
        let controls = crate::screens::code_column::delivery::DockControls {
            status: resolve_dock_status(Some(&summary), DockGitState::Ready),
            actions: resolve_dock_actions(&context),
            busy: false,
            loading: false,
            request_label: "PR",
            project: None,
            batch: None,
            reviewer: None,
        };
        buttons.set(Some(controls), cx);
    });
    click(cx, "header-review-changes");
    click(cx, "header-delivery");
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    assert_eq!(
        events.borrow().as_slice(),
        ["review-changes", "run-delivery"]
    );
    // Nothing changed: no "0" pill, the delivery menu stays.
    let clean = DockChangeSummary::default();
    buttons.update(cx, |buttons, cx| {
        let controls = crate::screens::code_column::delivery::DockControls {
            status: resolve_dock_status(Some(&clean), DockGitState::Ready),
            actions: resolve_dock_actions(&context),
            busy: false,
            loading: false,
            request_label: "PR",
            project: None,
            batch: None,
            reviewer: None,
        };
        buttons.set(Some(controls), cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("header-review-changes").is_none());
    assert!(cx.debug_bounds("header-delivery").is_some());
    // The team's reviewer closes the menu: "Pedir revisão ao Revisor".
    buttons.update(cx, |buttons, cx| {
        let controls = crate::screens::code_column::delivery::DockControls {
            status: resolve_dock_status(Some(&summary), DockGitState::Ready),
            actions: resolve_dock_actions(&context),
            busy: false,
            loading: false,
            request_label: "PR",
            project: None,
            batch: None,
            reviewer: Some(crate::screens::conversation::header::task_team::ReviewAsk {
                agent_id: "rev".into(),
                name: "Revisor".into(),
                avatar: agent("rev", "Revisor", Some("reviewer")).avatar,
                blocked: None,
            }),
        };
        buttons.set(Some(controls), cx);
    });
    cx.run_until_parked();
    click(cx, "header-delivery");
    cx.simulate_keystrokes("up enter");
    cx.run_until_parked();
    assert_eq!(
        events.borrow().as_slice(),
        ["review-changes", "run-delivery", "ask-reviewer"]
    );
}

#[gpui::test]
fn the_lineage_lists_the_childs_delegation_and_cancels_it(cx: &mut TestAppContext) {
    use crate::data::agents::{AgentState, SessionAgent};
    use crate::data::conversation::DelegationRecord;
    use dcc_core::domain::delegation::DelegationStatus;
    let (view, cx, _, server) = open(
        cx,
        vec![("/api/v1/delegations/d-1/cancel", 200, "{}".into())],
    );
    assert!(
        cx.debug_bounds("header-lineage").is_none(),
        "no lineage yet"
    );
    view.update(cx, |view, cx| {
        let mut next = data();
        next.delegations.insert(
            "d-1".into(),
            DelegationRecord {
                id: "d-1".into(),
                status: DelegationStatus::Running,
                mode: "implement".into(),
                created_at: "2026-10-26T10:00:00Z".into(),
                updated_at: String::new(),
                diff_summary: None,
                validation_summary: None,
                parent_turn_id: None,
                started_at: None,
                is_task: false,
                title: None,
                instruction: "corrigir o checkout".into(),
                result_summary: None,
                prompt: String::new(),
                touched_files: Vec::new(),
                provider_id: "claude".into(),
                model_id: None,
                child_session_id: Some("child".into()),
                implement: true,
                parent_session_id: "a".into(),
                worktree: None,
                shared_checkout: false,
                new_task: None,
            },
        );
        next.last_sequence = 9;
        view.apply(Rc::new(next), cx);
        let agent = SessionAgent {
            name: "Revisor".into(),
            avatar: dcc_core::domain::agent::AgentAvatar {
                shape: "octopus".to_string(),
                accessory: "none".to_string(),
                color: "violet".into(),
                arms: 2,
                eyes: "round".into(),
            },
            state: AgentState::Working,
        };
        view.header.agents = Arc::new([("a".to_string(), agent)].into_iter().collect());
        cx.notify();
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("agent-badge-a").is_some(),
        "the title's mascot"
    );
    click(cx, "header-lineage");
    assert!(cx.debug_bounds("lineage-child-0").is_some());
    click(cx, "lineage-cancel-0");
    let requests = server.join().unwrap();
    assert_eq!(requests[0].0, "POST /api/v1/delegations/d-1/cancel");
}

#[gpui::test]
fn ai_memory_shows_the_waiting_export_and_pins_a_source(cx: &mut TestAppContext) {
    let sources = r#"[{"path":"docs/a.md","title":"Guia <mark>checkout</mark>","snippet":"um","createdAt":"2026-10-08T15:22:00Z","kind":null}]"#;
    let pinned = r#"[{"sourceKey":"docs/a.md|Guia <mark>checkout</mark>|um","action":"pinned","correction":null,"updatedAt":"x"}]"#;
    let (view, cx, _, server) = open(
        cx,
        vec![
            (
                "/api/v1/sessions/a/ai-memory/export-status",
                200,
                r#"{"sessionId":"a","attempts":2,"nextAttemptAt":"x","lastError":"offline","eventCount":0}"#.into(),
            ),
            ("/api/v1/ai-memory/sidecar", 200, r#"{"mode":"managed","running":true}"#.into()),
            ("/api/v1/sessions/a/ai-memory/sources", 200, sources.into()),
            ("/api/v1/ai-memory/source-actions", 200, "[]".into()),
            ("/api/v1/ai-memory/source-actions", 200, "{}".into()),
            ("/api/v1/ai-memory/source-actions", 200, pinned.into()),
        ],
    );
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("ai-memory-export").is_some(),
        "the export waits"
    );
    click(cx, "header-ai-memory");
    assert!(cx.debug_bounds("ai-memory-source-0").is_some());
    click(cx, "ai-memory-pin-0");
    let requests = server.join().unwrap();
    let save = requests
        .iter()
        .find(|(line, _)| line == "POST /api/v1/ai-memory/source-actions")
        .expect("the pin saved");
    let body: Value = serde_json::from_str(&save.1).unwrap();
    assert_eq!(body["sourceKey"], "docs/a.md|Guia <mark>checkout</mark>|um");
    assert_eq!(body["action"], "pinned");
    cx.run_until_parked();
    let action = cx.update(|_, cx| {
        view.read(cx)
            .header
            .ai_memory
            .actions
            .values()
            .next()
            .map(|action| action.action.clone())
    });
    assert_eq!(action.as_deref(), Some("pinned"));
}

fn agent(id: &str, name: &str, preset: Option<&str>) -> crate::data::agents::AgentRecord {
    crate::data::agents::AgentRecord {
        projects: Vec::new(),
        monthly_token_limit: None,
        tool_access: Default::default(),
        auto_start_tasks: false,
        may_call: Vec::new(),
        account_id: None,
        paths: Vec::new(),
        skills: Vec::new(),
        id: id.into(),
        name: name.into(),
        preset: preset.map(str::to_string),
        avatar: dcc_core::domain::agent::AgentAvatar {
            shape: "octopus".to_string(),
            accessory: "none".to_string(),
            color: "violet".into(),
            arms: 2,
            eyes: "round".into(),
        },
        provider_id: Some("codex".into()),
        model: None,
        effort: None,
        kickoff_prompt: "Escreva o guia do checkout".into(),
        role: String::new(),
        offer_prompt: String::new(),
        extra_instructions: String::new(),
        sessions: Vec::new(),
    }
}

#[gpui::test]
fn passing_a_task_to_an_agent_starts_its_bound_session_with_the_kickoff(cx: &mut TestAppContext) {
    let (view, cx, _, server) = open(
        cx,
        vec![
            (
                "/api/v1/sessions/start",
                200,
                r#"{"session":{"id":"s-new"}}"#.into(),
            ),
            ("/api/v1/sessions/s-new/agent", 200, r#"{"ok":true}"#.into()),
            (
                "/api/v1/sessions/s-new/turns",
                200,
                r#"{"turn":{"id":"t-1"}}"#.into(),
            ),
        ],
    );
    view.update(cx, |view, cx| {
        let mut next = data();
        next.new_thread = Some(crate::data::conversation::ThreadStart {
            workspace_id: "task".into(),
            project_id: "p".into(),
            additional_workspace_ids: Vec::new(),
            name: Some("Pagamentos".into()),
            auto_named: false,
        });
        next.last_sequence = 3;
        view.apply(Rc::new(next), cx);
    });
    let team = cx.update(|_, cx| view.read(cx).team.clone());
    team.update(cx, |team, cx| {
        team.set_agents(
            vec![
                agent("writer", "Escritor", None),
                agent("research", "Pesquisa", None),
                agent("rev", "Revisor", Some("reviewer")),
            ],
            cx,
        );
        team.set_has_changes(Some(false), cx);
        // The fixture's delegated child runs: that alone would block every call.
        assert!(team.busy);
        team.set_busy(false, cx);
    });
    cx.run_until_parked();
    // No pile of mascots in the header any more.
    assert!(cx.debug_bounds("call-agents").is_none());
    // The delivery menu's reviewer waits for changes.
    let ask = cx
        .update(|_, cx| team.read(cx).review_ask())
        .expect("the reviewer");
    assert_eq!(ask.agent_id, "rev");
    assert_eq!(ask.blocked, Some("agents.call.nothingToReview"));
    // Narrowed to another project, an agent leaves this task's team.
    team.update(cx, |team, cx| {
        let mut elsewhere = agent("writer", "Escritor", None);
        elsewhere.projects = vec!["other".into()];
        let mut agents = team.agents.clone();
        agents[0] = elsewhere;
        let all = team.agents.clone();
        team.set_agents(agents, cx);
        team.set_project(Some("p".into()), cx);
        assert_eq!(team.team().count(), 2);
        team.set_agents(all, cx);
    });
    // "Passar para um agente…" on the open task: called once it is read.
    view.update(cx, |view, cx| {
        let task = view.task_id.clone().expect("a task");
        view.hand_to(&task, "writer".into(), cx);
    });
    cx.run_until_parked();
    let requests = server.join().unwrap();
    let lines: Vec<&str> = requests.iter().map(|(line, _)| line.as_str()).collect();
    assert_eq!(
        lines,
        [
            "POST /api/v1/sessions/start",
            "POST /api/v1/sessions/s-new/agent",
            "POST /api/v1/sessions/s-new/turns",
        ]
    );
    let start: Value = serde_json::from_str(&requests[0].1).unwrap();
    assert_eq!(start["title"], "Escritor");
    assert_eq!(start["providerId"], "codex");
    let bind: Value = serde_json::from_str(&requests[1].1).unwrap();
    assert_eq!(bind["agentId"], "writer");
    let turn: Value = serde_json::from_str(&requests[2].1).unwrap();
    assert_eq!(turn["prompt"], "Escreva o guia do checkout");
    assert_eq!(turn["approvalPolicy"], "ask");
    assert_eq!(turn["effort"], "medium");
    cx.run_until_parked();
    assert!(cx.update(|_, cx| view.read(cx).header.calling.is_none()));
}

#[gpui::test]
fn a_narrow_header_shortens_the_title_instead_of_drawing_under_the_buttons(
    cx: &mut TestAppContext,
) {
    let (_view, cx, _events, _server) = open(cx, Vec::new());
    // The thread beside an open Browser: the buttons need the room.
    cx.simulate_resize(gpui::size(gpui::px(420.0), gpui::px(600.0)));
    cx.run_until_parked();
    let title = cx.debug_bounds("header-title").expect("the title");
    let resume = cx.debug_bounds("header-resume").expect("the first button");
    assert!(
        title.right() <= resume.left(),
        "the title ends at {:?}, the buttons start at {:?}",
        title.right(),
        resume.left()
    );
}

#[gpui::test]
fn a_narrow_header_shortens_the_machine_instead_of_drawing_it_under_the_buttons(
    cx: &mut TestAppContext,
) {
    let (view, cx, _events, _server) = open(cx, Vec::new());
    view.update(cx, |view, cx| {
        view.apply(
            Rc::new(Conversation {
                workspace_path: Some("dcc-machine://m-header/home/dcc/app".into()),
                ..data()
            }),
            cx,
        );
    });
    cx.run_until_parked();
    let whole = cx.debug_bounds("header-machine").expect("the machine");
    let buttons = |cx: &mut VisualTestContext| {
        let first = cx.debug_bounds("header-resume").expect("the first button");
        let bar = cx.debug_bounds("conversation-header").expect("the header");
        bar.right() - first.left()
    };
    // Room for the buttons and little more than the machine's icon.
    let room = buttons(cx) + gpui::px(16.0 + 12.0 + 50.0);
    cx.simulate_resize(gpui::size(room, gpui::px(600.0)));
    cx.run_until_parked();
    let chip = cx.debug_bounds("header-machine").expect("the machine");
    let resume = cx.debug_bounds("header-resume").expect("the first button");
    assert!(
        chip.right() <= resume.left(),
        "the machine ends at {:?}, the buttons start at {:?}",
        chip.right(),
        resume.left()
    );
    assert!(
        chip.size.width < whole.size.width && chip.size.width > gpui::px(30.0),
        "whole {:?}, now {:?}, title {:?}",
        whole.size.width,
        chip.size.width,
        cx.debug_bounds("header-title")
            .map(|title| title.size.width)
    );
}

#[gpui::test]
fn away_from_the_end_a_button_takes_the_thread_back_down(cx: &mut TestAppContext) {
    let (view, cx, _events, _server) = open(cx, Vec::new());
    let prompts: Vec<String> = (0..40).map(|index| format!("Pergunta {index}")).collect();
    let texts: Vec<&str> = prompts.iter().map(String::as_str).collect();
    view.update(cx, |view, cx| {
        view.apply(
            Rc::new(Conversation {
                rows: rows_with(&texts[..30]),
                ..data()
            }),
            cx,
        );
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("conversation-scroll-jump").is_none(),
        "at the end, no button"
    );
    // The person scrolls up; then the agent keeps working.
    view.update(cx, |view, cx| {
        view.list.scroll_to(gpui::ListOffset {
            item_ix: 0,
            offset_in_item: gpui::px(0.0),
        });
        view.apply(
            Rc::new(Conversation {
                rows: rows_with(&texts),
                running: true,
                ..data()
            }),
            cx,
        );
        assert!(view.new_activity, "something new arrived out of sight");
    });
    cx.run_until_parked();
    let pill = cx
        .debug_bounds("conversation-scroll-jump")
        .expect("the button while away");
    assert!(pill.size.width > gpui::px(32.0), "a running turn widens it");
    cx.simulate_click(pill.center(), Modifiers::none());
    cx.run_until_parked();
    view.update(cx, |view, _| {
        assert!(view.list.is_following_tail());
        assert!(!view.new_activity);
    });
    assert!(cx.debug_bounds("conversation-scroll-jump").is_none());
}

#[gpui::test]
fn an_agents_own_conversation_shows_no_code_tools(cx: &mut TestAppContext) {
    let (view, cx, _, _server) = open(cx, vec![]);
    // Narrow: no details card taking the port out of the footer.
    cx.simulate_resize(gpui::size(gpui::px(900.0), gpui::px(800.0)));
    let context = crate::data::conversation::ExecutionContext {
        project_label: Some("Revisor".into()),
        current_branch: Some("main".into()),
        port: Some(41070),
        ..Default::default()
    };
    let task = |project: &str| Conversation {
        project_id: Some(project.into()),
        context: Some(context.clone()),
        ..data()
    };
    view.update(cx, |view, cx| view.apply(Rc::new(task("loja")), cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("header-terminal").is_some());
    assert!(cx.debug_bounds("task-port").is_some(), "a task's rail");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).composer.read(cx).placeholder_key(false)),
        "composer.placeholder.default"
    );

    view.update(cx, |view, cx| view.apply(Rc::new(task("dcc-agent-a")), cx));
    cx.run_until_parked();
    for tool in ["header-terminal", "header-browser", "task-port"] {
        assert!(cx.debug_bounds(tool).is_none(), "{tool} hidden");
    }
    assert!(cx.debug_bounds("header-resume").is_some());
    assert!(cx.debug_bounds("header-history").is_some());
    let composer = cx.update(|_, cx| view.read(cx).composer.read(cx).placeholder_key(false));
    assert_eq!(composer, "composer.placeholder.agent");
    let plan = cx.update(|_, cx| view.read(cx).composer.read(cx).placeholder_key(true));
    assert_eq!(plan, "composer.placeholder.plan");
}

#[gpui::test]
fn a_task_an_agent_opened_shows_where_it_came_from(cx: &mut TestAppContext) {
    use crate::data::task_origin::OriginRead;
    use dcc_core::domain::task_origin::{OriginStep, Started, TaskOrigin};
    let (view, cx, events, _server) = open(cx, Vec::new());
    // A task the person made: no line.
    assert!(cx.debug_bounds("task-origin").is_none());
    let step = |agent: &str, started| OriginStep {
        started,
        agent_id: agent.to_lowercase(),
        agent: agent.into(),
        session_id: format!("s-{agent}"),
        at: "2026-11-14T09:15:00Z".into(),
    };
    view.update(cx, |view, cx| {
        view.origin.read = Some(OriginRead {
            origin: TaskOrigin {
                steps: vec![
                    step(
                        "Suporte",
                        Started::Person {
                            excerpt: "o CEP não calcula frete".into(),
                        },
                    ),
                    step(
                        "Dev",
                        Started::Passed {
                            from: "Suporte".into(),
                            to: "Dev".into(),
                            request: "corrige o CEP".into(),
                        },
                    ),
                ],
                opened_at: "2026-11-14T09:17:00Z".into(),
            },
            thread: None,
        });
        cx.notify();
    });
    cx.run_until_parked();
    // "Pedido pelo Suporte, da sua conversa …": Suporte passed it to Dev,
    // and its conversation opens from the line.
    assert!(cx.debug_bounds("task-origin-asked").is_some());
    assert!(cx.debug_bounds("task-origin-working").is_none());
    click(cx, "task-origin-open");
    cx.run_until_parked();
    assert_eq!(events.borrow().last().copied(), Some("agent-room"));
    // The agent the task belongs to closes the line.
    view.update(cx, |view, cx| {
        let face = agent("dev", "Dev", None).avatar;
        view.set_working_agent(
            Some(crate::screens::conversation::origin::WorkingAgent {
                name: "Dev".into(),
                avatar: face,
            }),
            cx,
        );
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("task-origin-working").is_some());
}

#[gpui::test]
fn an_origin_asked_before_the_machine_was_known_is_asked_again(cx: &mut TestAppContext) {
    let (view, cx, _events, _server) = open(cx, Vec::new());
    view.update(cx, |view, cx| {
        view.origin.read = Some(Default::default());
        view.follow_origin("t", None, cx);
        assert!(view.origin.read.is_some(), "the same computer: kept");
        view.follow_origin("t", Some("vps"), cx);
        assert!(view.origin.read.is_none(), "asked again, now there");
    });
}
