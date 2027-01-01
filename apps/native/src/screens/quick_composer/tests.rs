//! The quick composer against a fake desktop and a real database: no
//! projects, a launch another run already holds and its release, choosing a
//! machine and a project there by keyboard, and what keeps the text.

use gpui::{TestAppContext, VisualTestContext, WindowAppearance, px, size};
use serde_json::json;

use super::{QuickComposer, QuickComposerEvent, Remote};
use crate::data::desktop_api::DesktopApi;
use crate::data::machines::Machine;
use crate::data::quick_composer::Launch;
use crate::theme::{Theme, ThemePreference};

fn provider() -> dcc_core::domain::provider::ProviderDescriptor {
    serde_json::from_value(json!({
        "id": "codex", "label": "Codex", "description": "",
        "models": [{ "id": "gpt", "label": "GPT", "description": "", "recommended": true,
            "effortLevels": ["low", "high"] }],
        "capabilities": { "streaming": true, "mcpSupport": "unsupported", "tools": true, "vision": true,
            "resumable": true, "experimental": false, "canBeDelegationTarget": true,
            "canRequestDelegation": true, "supportsReadOnlyDelegation": true,
            "supportsEditDelegation": true },
        "health": "Healthy", "stable": true
    }))
    .unwrap()
}

/// A database holding the project `project` at `root`.
fn database(dir: &std::path::Path) -> std::path::PathBuf {
    let db = crate::test_support::task_database(dir, "w-old", dir, None);
    drop(dcc_infra::db::SqliteSessionRepo::open(&db).unwrap());
    let repo = dcc_infra::db::SqliteWorkspaceRepo::open(&db).unwrap();
    futures::executor::block_on(dcc_core::ports::RepositoryRepo::save_repository(
        &repo,
        &dcc_core::domain::repository::Repository {
            id: dcc_core::domain::repository::RepositoryId("r-1".into()),
            project_id: dcc_core::domain::project::ProjectId("project".into()),
            name: "app".into(),
            display_name: Some("Meu app".into()),
            icon: None,
            color: None,
            logo: None,
            pinned_at: None,
            root_path: dir.to_string_lossy().into_owned(),
            base_branch: "main".into(),
            remote: None,
            remote_url: None,
            forge_provider: None,
            forge_login: None,
            created_at: "2026-10-28T00:00:00Z".into(),
            updated_at: "2026-10-28T00:00:00Z".into(),
        },
    ))
    .unwrap();
    db
}

fn open(cx: &mut TestAppContext) -> (gpui::Entity<QuickComposer>, &mut VisualTestContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_area::bind_keys(cx);
        crate::ui::text_input::bind_keys(cx);
    });
    let (quick, cx) = cx.add_window_view(QuickComposer::new);
    cx.simulate_resize(size(px(super::WIDTH), px(800.0)));
    (quick, cx)
}

#[gpui::test]
fn without_projects_there_is_still_a_conversation_to_start(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::test_support::task_database(dir.path(), "w-old", dir.path(), None);
    drop(dcc_infra::db::SqliteSessionRepo::open(&db).unwrap());
    let (quick, cx) = open(cx);
    quick.update_in(cx, |quick, window, cx| {
        quick.db_path = db;
        quick.refresh(window, cx);
    });
    cx.run_until_parked();
    quick.read_with(cx, |quick, _| {
        assert!(quick.selection.without_project);
        assert!(quick.project().is_none());
    });
    assert!(cx.debug_bounds("quick-mode").is_none(), "nothing of Git");
    // A project kept and gone since is never changed in silence.
    quick.update(cx, |quick, cx| {
        quick.selection.without_project = false;
        quick.selection.project_id = "gone".into();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("quick-notice").is_some());
    assert!(cx.debug_bounds("quick-open-main").is_some());
    assert!(quick.read_with(cx, |quick, cx| quick.blocked(cx)));
}

#[gpui::test]
fn a_held_launch_keeps_its_prompt_until_released(cx: &mut TestAppContext) {
    use crate::test_support::fake_desktop_routes;
    let dir = tempfile::tempdir().unwrap();
    let db = database(dir.path());
    let held = json!({
        "id": "l-1", "revision": 4, "phase": "sending",
        "request": { "projectId": "project", "rootPath": "/repo", "baseBranch": "main",
            "isolationMode": "protectedWorktree", "providerId": "codex", "modelId": "gpt",
            "providerRuntime": null, "turn": { "rawPrompt": "Corrija o login", "envelope": {} } },
        "workspaceId": "w-1", "sessionId": null, "error": null
    });
    let released = {
        let mut released = held.clone();
        released["revision"] = json!(5);
        released["phase"] = json!("failed");
        released["error"] = json!("interrompido");
        released
    };
    let (port, desktop) = fake_desktop_routes(vec![
        (
            "/api/v1/quick-composer/status",
            200,
            json!({ "supported": true, "shortcut": null, "shortcutError": false, "launch": null })
                .to_string(),
        ),
        ("/api/v1/quick-composer/begin", 200, held.to_string()),
        (
            "/api/v1/quick-composer/checkpoint",
            200,
            released.to_string(),
        ),
    ]);
    let (quick, cx) = open(cx);
    quick.update_in(cx, |quick, window, cx| {
        quick.db_path = db;
        quick.api = Some(DesktopApi::new(port, "k"));
        quick.composer.update(cx, |composer, _| {
            composer.catalog = Some(std::sync::Arc::new(vec![provider()]));
            composer.catalog_at = Some(std::time::Instant::now());
        });
        quick.refresh(window, cx);
    });
    cx.run_until_parked();
    // The project, Worktree by default, and something to run it on.
    let (project, mode, blocked) = quick.read_with(cx, |quick, cx| {
        (
            quick.project().map(|project| project.display_name.clone()),
            quick.selection.mode(),
            quick.blocked(cx),
        )
    });
    assert_eq!(
        (project.as_deref(), mode, blocked),
        (Some("Meu app"), "protectedWorktree", false)
    );
    assert!(cx.debug_bounds("quick-notice").is_none());
    // The checkout itself, for this project: ⌘P, "Worktree" unticked.
    cx.simulate_keystrokes("cmd-p");
    let bounds = cx.debug_bounds("quick-worktree").unwrap();
    cx.simulate_click(bounds.center(), gpui::Modifiers::none());
    let mode = quick.read_with(cx, |quick, _| quick.selection.mode());
    assert_eq!(mode, "localDirect");
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("quick-chooser").is_none());
    // Another run holds a launch: the send stops there, the prompt kept.
    quick.update_in(cx, |quick, window, cx| {
        quick.composer.update(cx, |composer, cx| {
            composer
                .input
                .update(cx, |input, cx| input.set_text("Outra coisa", cx));
            composer.send(window, cx);
        });
    });
    cx.run_until_parked();
    let (busy, unfinished) = quick.read_with(cx, |quick, _| (quick.busy, quick.unfinished()));
    assert!(!busy && unfinished);
    assert!(cx.debug_bounds("quick-notice").is_some());
    let kept = quick.read_with(cx, |quick, cx| quick.composer.read(cx).prompt(cx));
    assert_eq!(kept, "Outra coisa");
    assert!(cx.debug_bounds("quick-recover").is_some());
    // "Já conferi a tarefa": released, a new one may go.
    let bounds = cx.debug_bounds("quick-recover").unwrap();
    cx.simulate_click(bounds.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let seen = desktop.join().unwrap();
    assert!(!quick.read_with(cx, |quick, _| quick.unfinished()));
    let (_, begin) = seen
        .iter()
        .find(|(path, _)| path.ends_with("/begin"))
        .unwrap();
    let begin: serde_json::Value = serde_json::from_str(begin).unwrap();
    assert_eq!(begin["request"]["turn"]["rawPrompt"], "Outra coisa");
    assert_eq!(begin["request"]["isolationMode"], "localDirect");
    assert_eq!(begin["request"]["providerId"], "codex");
    assert_eq!(begin["request"]["machine"], serde_json::Value::Null);
    assert_eq!(begin["request"]["includeLinkedFolders"], true);
    let (_, checkpoint) = seen
        .iter()
        .find(|(path, _)| path.ends_with("/checkpoint"))
        .unwrap();
    let checkpoint: serde_json::Value = serde_json::from_str(checkpoint).unwrap();
    assert_eq!(
        (
            checkpoint["phase"].as_str(),
            checkpoint["revision"].as_u64()
        ),
        (Some("failed"), Some(5))
    );
}

fn repository(id: &str, url: &str) -> serde_json::Value {
    json!({
        "id": id, "projectId": format!("p-{id}"), "name": id, "displayName": null,
        "icon": null, "color": null, "logo": null, "pinnedAt": null,
        "rootPath": format!("/home/dcc/projetos/{id}"), "baseBranch": "develop", "remote": null,
        "remoteUrl": url, "forgeProvider": null, "forgeLogin": null,
        "createdAt": "2026-11-01", "updatedAt": "2026-11-01"
    })
}

fn vps() -> Machine {
    Machine {
        id: "m-quick".into(),
        name: "VPS Hostinger".into(),
        connected: true,
        ..Machine::default()
    }
}

fn write(quick: &gpui::Entity<QuickComposer>, text: &str, cx: &mut VisualTestContext) {
    quick.update(cx, |quick, cx| {
        quick
            .composer
            .update(cx, |composer, cx| composer.set_quick_prompt(text, cx))
    });
}

fn written(quick: &gpui::Entity<QuickComposer>, cx: &mut VisualTestContext) -> String {
    quick.read_with(cx, |quick, cx| quick.composer.read(cx).prompt(cx))
}

#[gpui::test]
fn a_machine_and_its_project_are_picked_by_keyboard_and_keep_the_text(cx: &mut TestAppContext) {
    let (port, desktop) = crate::test_support::fake_desktop_routes(vec![
        (
            "/api/v1/machines/m-quick/proxy/api/v1/task-list",
            200,
            json!({ "repositories": [
                repository("outro", "https://github.com/a/outro"),
                repository("integracao", "https://github.com/a/integracao"),
            ] })
            .to_string(),
        ),
        (
            "/api/v1/task-list",
            200,
            json!({ "repositories": [repository("so-aqui", "https://github.com/a/so-aqui")] })
                .to_string(),
        ),
    ]);
    let (quick, cx) = open(cx);
    cx.run_until_parked();
    let (this_mac, machine) = (quick.clone(), vps());
    this_mac.update(cx, |quick, cx| {
        quick.api = Some(DesktopApi::new(port, "k"));
        quick.machines = vec![machine];
        quick.selection.without_project = false;
        quick.projects = vec![crate::data::tasks::Project::from_repository(
            &serde_json::from_value(repository("app", "https://github.com/a/app")).unwrap(),
        )];
        quick.selection.project_id = "p-app".into();
        quick.point_composer(cx);
    });
    write(&quick, "Corrija o cupom", cx);
    cx.simulate_keystrokes("cmd-p tab");
    assert!(crate::test_support::desktop_done(&desktop, || {
        cx.run_until_parked()
    }));
    cx.run_until_parked();
    // The first project there stands, and the one only here is offered.
    let (rows, picked) = quick.read_with(cx, |quick, cx| {
        (quick.rows(cx).len(), quick.project().unwrap().project_id)
    });
    assert_eq!((rows, picked.as_str()), (4, "p-outro"));
    let highlighted = quick.read_with(cx, |quick, _| quick.chooser.as_ref().unwrap().highlighted);
    assert_eq!(
        highlighted, 1,
        "⏎ stays on a project, not on \"Sem projeto\""
    );
    cx.simulate_input("integ");
    cx.simulate_keystrokes("enter");
    let (request, machine) = quick.read_with(cx, |quick, cx| {
        assert!(quick.chooser.is_none());
        (
            quick.request(
                quick.project(),
                crate::screens::composer::QuickTurn {
                    prompt: "x".into(),
                    options: Default::default(),
                    provider_id: "codex".into(),
                    model_id: "gpt".into(),
                },
            ),
            quick.composer.read(cx).machine().map(str::to_string),
        )
    });
    assert_eq!(machine.as_deref(), Some("m-quick"));
    assert_eq!(request.machine.as_deref(), Some("m-quick"));
    assert_eq!(request.root_path, "/home/dcc/projetos/integracao");
    assert_eq!(request.base_branch, "develop");
    assert!(!request.include_linked_folders, "folders are this Mac's");
    assert_eq!(written(&quick, cx), "Corrija o cupom");
}

#[gpui::test]
fn a_machine_that_does_not_answer_holds_the_send_and_keeps_the_text(cx: &mut TestAppContext) {
    let (quick, cx) = open(cx);
    cx.run_until_parked();
    quick.update(cx, |quick, cx| {
        quick.machines = vec![vps()];
        quick.selection.machine = Some("m-quick".into());
        quick.selection.on_machines.insert(
            "m-quick".into(),
            crate::data::quick_selection::Picked {
                project_id: "p".into(),
                display_name: "integracao-trevofy-pagamentos-recorrentes".into(),
                root_path: "/home/dcc/projetos/integracao".into(),
                ..Default::default()
            },
        );
        quick.point_composer(cx);
        quick.remote = Remote::Failed;
        cx.notify();
    });
    write(&quick, "Corrija o cupom", cx);
    cx.run_until_parked();
    assert!(cx.debug_bounds("quick-again").is_some());
    let send = quick.read_with(cx, |quick, cx| quick.composer.read(cx).can_send(cx));
    assert!(!send);
    // A long project name gives way: the computer and the ✕ stay whole.
    let card = cx.debug_bounds("quick-card").unwrap();
    let computer = cx.debug_bounds("quick-computer").unwrap();
    let close = cx.debug_bounds("quick-close").unwrap();
    assert!(computer.right() <= close.left() && close.right() <= card.right());
    let change = cx.debug_bounds("quick-change").unwrap();
    cx.simulate_click(change.center(), gpui::Modifiers::none());
    assert!(cx.debug_bounds("quick-chooser").is_some());
    assert_eq!(written(&quick, cx), "Corrija o cupom");
}

#[gpui::test]
fn a_mac_that_is_only_a_screen_goes_to_its_machine(cx: &mut TestAppContext) {
    let (quick, cx) = open(cx);
    cx.run_until_parked();
    quick.update_in(cx, |quick, window, cx| {
        quick.machines = vec![vps()];
        quick.screen_only.on = true;
        quick.settle_place();
        assert_eq!(quick.selection.machine.as_deref(), Some("m-quick"));
        // This Mac is not offered back.
        quick.set_place(None, window, cx);
        assert_eq!(quick.selection.machine.as_deref(), Some("m-quick"));
    });
}

#[gpui::test]
fn esc_closes_what_is_open_and_then_the_window(cx: &mut TestAppContext) {
    let (quick, cx) = open(cx);
    cx.run_until_parked();
    let closed = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = closed.clone();
    cx.update(|_, cx| {
        cx.subscribe(&quick, move |_, event, _| {
            seen.set(matches!(event, QuickComposerEvent::Close))
        })
        .detach();
    });
    quick.update_in(cx, |quick, window, cx| quick.open_chooser(window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("quick-chooser").is_none());
    assert!(!closed.get());
    // The text has the keys again, and takes Esc for itself.
    cx.simulate_keystrokes("escape");
    assert!(closed.get());
}

#[gpui::test]
fn an_interrupted_launch_says_what_is_known(cx: &mut TestAppContext) {
    let (quick, cx) = open(cx);
    quick.read_with(cx, |_, cx| {
        let said = |launch: &Launch| super::notices::interrupted(launch, cx).to_string();
        let mut launch = Launch {
            phase: "failed".into(),
            error: Some("sem espaço em disco".into()),
            ..Launch::default()
        };
        assert_eq!(
            said(&launch),
            "A tarefa não foi criada. sem espaço em disco"
        );
        launch.workspace_id = Some("w".into());
        assert_eq!(
            said(&launch),
            "A tarefa foi criada, mas não sei se o pedido chegou."
        );
    });
}

#[gpui::test]
fn without_a_project_is_the_first_choice_and_goes_along_to_a_machine(cx: &mut TestAppContext) {
    let (quick, cx) = open(cx);
    cx.run_until_parked();
    quick.update(cx, |quick, cx| {
        quick.machines = vec![vps()];
        quick.projects = vec![crate::data::tasks::Project::from_repository(
            &serde_json::from_value(repository("app", "https://github.com/a/app")).unwrap(),
        )];
        quick.selection.without_project = false;
        quick.selection.project_id = "p-app".into();
        quick.composer.update(cx, |composer, _| {
            composer.catalog = Some(std::sync::Arc::new(vec![provider()]));
            composer.catalog_at = Some(std::time::Instant::now());
        });
        quick.point_composer(cx);
    });
    write(&quick, "Compara os planos", cx);
    cx.simulate_keystrokes("cmd-p up enter");
    cx.run_until_parked();
    quick.read_with(cx, |quick, cx| {
        assert!(quick.chooser.is_none() && quick.selection.without_project);
        assert!(!quick.blocked(cx));
    });
    assert!(cx.debug_bounds("conversation-tile").is_some());
    assert!(cx.debug_bounds("quick-mode").is_none(), "nothing of Git");
    assert!(cx.debug_bounds("composer-no-project").is_none());
    assert_eq!(written(&quick, cx), "Compara os planos");

    // The computer changes, the choice stays; its options are a project's.
    cx.simulate_keystrokes("cmd-p tab");
    cx.run_until_parked();
    assert!(cx.debug_bounds("quick-worktree").is_none());
    quick.read_with(cx, |quick, cx| {
        assert_eq!(quick.selection.machine.as_deref(), Some("m-quick"));
        assert!(quick.selection.without_project);
        assert_eq!(quick.chooser.as_ref().unwrap().highlighted, 0);
        let request = quick.request(
            quick.project(),
            crate::screens::composer::QuickTurn {
                prompt: "x".into(),
                options: Default::default(),
                provider_id: "codex".into(),
                model_id: "gpt".into(),
            },
        );
        assert!(request.without_project && request.project_id.is_empty());
        assert_eq!(request.isolation_mode, "localDirect");
        assert_eq!(quick.composer.read(cx).prompt(cx), "Compara os planos");
    });
}

#[gpui::test]
fn a_conversation_that_did_not_start_keeps_the_text_and_offers_again(cx: &mut TestAppContext) {
    let (quick, cx) = open(cx);
    cx.run_until_parked();
    quick.update(cx, |quick, cx| {
        quick.selection.without_project = true;
        quick.launch = Some(Launch {
            phase: "failed".into(),
            error: Some("sem espaço".into()),
            request: crate::data::quick_composer::Request {
                without_project: true,
                ..Default::default()
            },
            ..Launch::default()
        });
        let said = super::notices::interrupted(quick.launch.as_ref().unwrap(), cx);
        assert_eq!(
            said,
            "Não deu para criar a pasta da conversa. Seu texto está guardado."
        );
        cx.notify();
    });
    write(&quick, "Compara os planos", cx);
    cx.run_until_parked();
    assert!(cx.debug_bounds("quick-recover").is_none());
    let (port, desktop) = crate::test_support::fake_desktop_routes(vec![(
        "/api/v1/quick-composer/begin",
        500,
        "{}".into(),
    )]);
    quick.update(cx, |quick, cx| {
        quick.api = Some(DesktopApi::new(port, "k"));
        quick.composer.update(cx, |composer, _| {
            composer.catalog = Some(std::sync::Arc::new(vec![provider()]));
            composer.catalog_at = Some(std::time::Instant::now());
        });
        quick.point_composer(cx);
    });
    // Another destination drops what failed in the last one.
    quick.update_in(cx, |quick, window, cx| {
        quick.pick_without_project(window, cx);
        assert!(!quick.unfinished());
        quick.reviewed = None;
        cx.notify();
    });
    cx.run_until_parked();
    let again = cx.debug_bounds("quick-start-again").unwrap();
    cx.simulate_click(again.center(), gpui::Modifiers::none());
    assert!(crate::test_support::desktop_done(&desktop, || {
        cx.run_until_parked()
    }));
    let begin: serde_json::Value = serde_json::from_str(&desktop.join().unwrap()[0].1).unwrap();
    assert_eq!(begin["request"]["withoutProject"], true);
    assert_eq!(begin["request"]["turn"]["rawPrompt"], "Compara os planos");
    assert_eq!(written(&quick, cx), "Compara os planos");
}
