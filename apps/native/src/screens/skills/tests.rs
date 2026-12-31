//! The page over a checkout of its own and a desktop that answers the
//! writes: it lists the source's skills and the context, a new skill is
//! checked then saved and compiled, a card is deleted, the catalog's preset
//! opens with its agents, no project asks for one, a project with no task is
//! only read, and a draft holds the page where it is.

use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, WindowAppearance};

use super::{Section, Skills};
use crate::data::desktop_api::DesktopApi;
use crate::data::skill_places::{SkillPlaces, SkillProject, SkillTask};
use crate::test_support::fake_desktop_routes;
use crate::theme::{Theme, ThemePreference};

fn setup(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
        crate::ui::text_area::bind_keys(cx);
    });
}

/// A checkout with one skill in its source.
fn checkout() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_string_lossy().into_owned();
    dcc_infra::skills::save_skill(
        &root,
        dcc_infra::skills::SkillRecord {
            name: "review-pr".into(),
            description: "Reviews a pull request".into(),
            body: "Read the diff.".into(),
            target_agents: vec!["claude".into()],
            disable_model_invocation: true,
            scope: "project".into(),
            source_url: None,
        },
    )
    .unwrap();
    dir
}

fn open(root: Option<String>, cx: &mut TestAppContext) -> (Entity<Skills>, &mut VisualTestContext) {
    setup(cx);
    let (skills, cx) = cx.add_window_view(Skills::new);
    cx.simulate_resize(gpui::size(gpui::px(1200.0), gpui::px(900.0)));
    skills.update(cx, |skills, cx| {
        let places = root.map_or_else(SkillPlaces::default, |root| SkillPlaces {
            projects: vec![project(&root)],
            tasks: vec![task("t-1", &root, &root)],
        });
        skills.set_places(places, cx);
        skills.enter(Some("t-1".into()), cx);
    });
    cx.run_until_parked();
    (skills, cx)
}

fn project(root: &str) -> SkillProject {
    SkillProject {
        root: root.into(),
        name: root.into(),
    }
}

fn task(id: &str, project: &str, checkout: &str) -> SkillTask {
    SkillTask {
        id: id.into(),
        task: id.into(),
        name: id.into(),
        project: project.into(),
        checkout: checkout.into(),
        machine: None,
    }
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("no {selector}"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn it_lists_the_source_and_saves_a_new_skill(cx: &mut TestAppContext) {
    let dir = checkout();
    let root = dir.path().to_string_lossy().into_owned();
    let (skills, cx) = open(Some(root.clone()), cx);
    cx.update(|_, cx| {
        let skills = skills.read(cx);
        assert_eq!(skills.skills.len(), 1);
        assert!(!skills.detections.is_empty());
    });
    assert!(cx.debug_bounds("skills-card-0").is_some());
    assert!(cx.debug_bounds("skills-detail").is_some());
    // The search narrows the list.
    click(cx, "skills-search");
    cx.simulate_input("nada");
    cx.run_until_parked();
    assert!(cx.debug_bounds("skills-card-0").is_none());
    cx.simulate_keystrokes("cmd-a backspace");
    cx.run_until_parked();
    let ok = r#"{"ok":true}"#.to_string();
    let (port, server) = fake_desktop_routes(vec![
        ("/api/v1/skills/save", 200, ok.clone()),
        ("/api/v1/skills/compile", 200, ok.clone()),
        ("/api/v1/skills/delete", 200, ok.clone()),
        ("/api/v1/skills/compile", 200, ok),
    ]);
    cx.update(|_, cx| skills.update(cx, |skills, _| skills.set_api(DesktopApi::new(port, "k"))));
    click(cx, "skills-new");
    // A bad name is refused before anything goes out.
    cx.simulate_input("Bad Name");
    click(cx, "skills-save");
    assert!(cx.update(|_, cx| skills.read(cx).form.is_some()));
    cx.simulate_keystrokes("cmd-a backspace");
    cx.simulate_input("ship-it");
    cx.update(|window, cx| {
        let form = skills.read(cx).form.as_ref().unwrap();
        let focus = gpui::Focusable::focus_handle(form.description.read(cx), cx);
        window.focus(&focus, cx);
    });
    cx.simulate_input("Ships the change");
    click(cx, "skills-target-codex");
    click(cx, "skills-body");
    cx.simulate_input("Read the diff.");
    click(cx, "skills-save");
    cx.update(|_, cx| assert!(skills.read(cx).form.is_none()));
    click(cx, "skills-delete");
    let seen = server.join().unwrap();
    let paths: Vec<&str> = seen.iter().map(|(request, _)| request.as_str()).collect();
    assert_eq!(
        paths,
        [
            "POST /api/v1/skills/save",
            "POST /api/v1/skills/compile",
            "POST /api/v1/skills/delete",
            "POST /api/v1/skills/compile",
        ]
    );
    let saved: serde_json::Value = serde_json::from_str(&seen[0].1).unwrap();
    assert_eq!(saved["projectRoot"], root.as_str());
    assert_eq!(saved["workspaceId"], "t-1");
    assert_eq!(saved["skill"]["name"], "ship-it");
    assert_eq!(saved["skill"]["body"], "Read the diff.");
    assert_eq!(
        saved["skill"]["targetAgents"],
        serde_json::json!(["claude", "codex"])
    );
    let deleted: serde_json::Value = serde_json::from_str(&seen[2].1).unwrap();
    assert_eq!(deleted["name"], "review-pr");
}

#[gpui::test]
fn the_sections_and_the_catalogs_preset(cx: &mut TestAppContext) {
    let dir = checkout();
    let (skills, cx) = open(Some(dir.path().to_string_lossy().into_owned()), cx);
    click(cx, "skills-section-1");
    assert_eq!(
        cx.update(|_, cx| skills.read(cx).section),
        Section::Detected
    );
    assert!(cx.debug_bounds("skills-detection-0").is_some());
    click(cx, "skills-section-2");
    assert!(cx.debug_bounds("skills-preset-0").is_some());
    click(cx, "skills-preset-use");
    cx.update(|_, cx| {
        let form = skills.read(cx).form.as_ref().expect("the preset's form");
        assert!(form.from_catalog);
        assert_eq!(form.targets.len(), 5);
    });
    click(cx, "skills-cancel");
    assert!(cx.update(|_, cx| skills.read(cx).form.is_none()));
}

#[gpui::test]
fn without_a_project_it_asks_for_one(cx: &mut TestAppContext) {
    let (skills, cx) = open(None, cx);
    assert!(cx.update(|_, cx| skills.read(cx).skills.is_empty()));
    assert!(cx.debug_bounds("skills-section-0").is_none());
}

#[gpui::test]
fn a_rule_is_written_from_the_example_and_deleted(cx: &mut TestAppContext) {
    let dir = checkout();
    let root = dir.path().to_string_lossy().into_owned();
    dcc_infra::project_rules::save_rule(
        &root,
        dcc_core::domain::project_rules::ProjectRule {
            title: "Checkout nunca trava".into(),
            body: "1x à vista.".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let (skills, cx) = open(Some(root.clone()), cx);
    click(cx, "skills-section-3");
    assert_eq!(cx.update(|_, cx| skills.read(cx).section), Section::Rules);
    assert!(cx.debug_bounds("rules-card-0").is_some());
    let ok = r#"{"ok":true,"name":"testes-junto-com-o-codigo"}"#.to_string();
    let (port, server) = fake_desktop_routes(vec![
        ("/api/v1/rules/save", 200, ok.clone()),
        ("/api/v1/rules/delete", 200, ok),
    ]);
    cx.update(|_, cx| skills.update(cx, |skills, _| skills.set_api(DesktopApi::new(port, "k"))));
    click(cx, "rules-example-tests");
    cx.update(|_, cx| {
        let form = skills
            .read(cx)
            .rule_form
            .as_ref()
            .expect("the example's form");
        assert_eq!(form.title.read(cx).text(), "Testes junto com o código");
        assert!(form.requires_changed.read(cx).text().contains("*.test.*"));
    });
    assert!(cx.update(|_, cx| skills.read(cx).adding()));
    // Anywhere in the text's box takes the click, not its first line only.
    click(cx, "rules-body");
    cx.simulate_input("Sem teste, sem entrega.");
    click(cx, "rules-save");
    cx.update(|_, cx| {
        let skills = skills.read(cx);
        assert!(skills.rule_form.is_none());
        assert_eq!(skills.picked.as_deref(), Some("testes-junto-com-o-codigo"));
    });
    click(cx, "rules-delete");
    let seen = server.join().unwrap();
    let paths: Vec<&str> = seen.iter().map(|(request, _)| request.as_str()).collect();
    assert_eq!(
        paths,
        ["POST /api/v1/rules/save", "POST /api/v1/rules/delete"]
    );
    let saved: serde_json::Value = serde_json::from_str(&seen[0].1).unwrap();
    assert_eq!(saved["checkoutRoot"], root.as_str());
    assert_eq!(saved["rule"]["name"], "");
    let body = saved["rule"]["body"].as_str().unwrap();
    assert!(body.contains("Sem teste, sem entrega."), "{body}");
    assert_eq!(saved["rule"]["whenChanged"][0], "src/**");
    let deleted: serde_json::Value = serde_json::from_str(&seen[1].1).unwrap();
    assert_eq!(deleted["name"], "checkout-nunca-trava");
}

/// Nothing written yet asks one question; a test is written, its draft is
/// kept by the person, and the agent's requests go out with the task.
#[gpui::test]
fn the_tests_tab_writes_a_test_and_asks_the_agent(cx: &mut TestAppContext) {
    use std::{cell::RefCell, rc::Rc};
    let dir = checkout();
    let root = dir.path().to_string_lossy().into_owned();
    let (skills, cx) = open(Some(root.clone()), cx);
    let asked: Rc<RefCell<Vec<(String, String)>>> = Rc::default();
    let heard = asked.clone();
    let _events = cx.update(|_, cx| {
        cx.subscribe(&skills, move |_, event: &super::SkillsEvent, _| {
            if let super::SkillsEvent::AskAgent { task, text } = event {
                heard.borrow_mut().push((task.clone(), text.clone()));
            }
        })
    });
    click(cx, "skills-section-4");
    assert_eq!(cx.update(|_, cx| skills.read(cx).section), Section::Testing);
    assert!(cx.debug_bounds("testing-empty").is_some());
    click(cx, "testing-draft");
    assert_eq!(asked.borrow()[0].0, "t-1");
    assert!(asked.borrow()[0].1.contains("testing.draft.md"));

    let ok = r#"{"ok":true}"#.to_string();
    let (port, server) = fake_desktop_routes(vec![
        ("/api/v1/testing/change", 200, ok.clone()),
        ("/api/v1/testing/change", 200, ok),
    ]);
    cx.update(|_, cx| skills.update(cx, |skills, _| skills.set_api(DesktopApi::new(port, "k"))));
    // The environment and the account may come before the first test.
    for kind in ["testing-new-environment", "testing-new-account"] {
        click(cx, kind);
        assert!(cx.update(|_, cx| skills.read(cx).testing_form.is_some()));
        click(cx, "testing-cancel");
        assert!(cx.debug_bounds("testing-empty").is_some());
    }
    click(cx, "testing-new-flow");
    cx.simulate_input("Comprar com cartão");
    // Without a step it is not a test: nothing is sent.
    click(cx, "testing-save");
    assert!(cx.update(|_, cx| skills.read(cx).testing_form.is_some()));
    click(cx, "testing-list");
    cx.simulate_input("1. Pagar\n2. Ver o pedido");
    // What the desktop writes, as the page reads it back.
    let folder = dir.path().join(".devcommandcenter");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("testing.md"),
        "## Flow: Comprar com cartão\n\n1. Pagar\n2. Ver o pedido\n",
    )
    .unwrap();
    std::fs::write(
        folder.join("testing.draft.md"),
        "## Flow: Entrar na conta\n\n1. Entrar\n",
    )
    .unwrap();
    click(cx, "testing-save");
    assert!(cx.update(|_, cx| skills.read(cx).testing_form.is_none()));
    assert!(cx.debug_bounds("testing-steps").is_some());
    click(cx, "testing-now");
    assert!(asked.borrow()[1].1.contains("“Comprar com cartão”"));

    // The draft is first in the list, and only the person's OK keeps it.
    click(cx, "testing-card-0");
    click(cx, "testing-draft-save");
    let sent: Vec<serde_json::Value> = server
        .join()
        .unwrap()
        .iter()
        .map(|(_, body)| serde_json::from_str(body).unwrap())
        .collect();
    assert_eq!(sent[0]["checkoutRoot"], root.as_str());
    assert_eq!(sent[0]["workspaceId"], "t-1");
    let change: dcc_core::domain::project_testing::TestingChange =
        serde_json::from_value(sent[0]["change"].clone()).unwrap();
    let dcc_core::domain::project_testing::TestingChange::SaveFlow { flow, .. } = change else {
        panic!("{}", sent[0]);
    };
    assert_eq!(flow.name, "Comprar com cartão");
    assert_eq!(flow.steps, ["Pagar", "Ver o pedido"]);
    assert!(serde_json::from_value::<dcc_core::domain::project_testing::TestingChange>(
        sent[1]["change"].clone()
    )
    .is_ok_and(|change| matches!(
        change,
        dcc_core::domain::project_testing::TestingChange::AcceptDraft
    )));
}

/// The test account: its secrets go to this computer and never come back.
#[gpui::test]
fn a_test_account_is_kept_and_only_its_dots_are_shown(cx: &mut TestAppContext) {
    let dir = checkout();
    let root = dir.path().to_string_lossy().into_owned();
    let folder = dir.path().join(".devcommandcenter");
    std::fs::create_dir_all(&folder).unwrap();
    let local = "## Environment: Local\n\n- port: 3000\n- type: test\n";
    std::fs::write(folder.join("testing.md"), local).unwrap();
    let (skills, cx) = open(Some(root.clone()), cx);
    click(cx, "skills-section-4");
    const LIST: &str = "/api/v1/testing/accounts";
    let kept = r#"{"accounts":[{"name":"Lojista","kept":true,"login":"ana@loja.test","hasTotp":true,"sites":["http://localhost:3000"]}]}"#;
    let ok = r#"{"ok":true}"#;
    let (port, server) = fake_desktop_routes(vec![
        ("/api/v1/testing/accounts/save", 200, ok.into()),
        (LIST, 200, kept.into()),
        ("/api/v1/testing/accounts/save", 200, ok.into()),
        (LIST, 200, kept.into()),
        ("/api/v1/testing/accounts/delete", 200, ok.into()),
    ]);
    cx.update(|_, cx| skills.update(cx, |skills, _| skills.set_api(DesktopApi::new(port, "k"))));
    let write = |cx: &mut VisualTestContext, field: &'static str, text: &str| {
        skills.update_in(cx, |skills, window, cx| {
            let form = skills.testing_form.as_ref().unwrap();
            let fields = form.account.as_ref().unwrap();
            let input = match field {
                "name" => &form.name,
                "login" => &fields.login,
                "password" => &fields.password,
                _ => &fields.totp,
            };
            let focus = gpui::Focusable::focus_handle(input.read(cx), cx);
            window.focus(&focus, cx);
        });
        cx.run_until_parked();
        cx.simulate_input(text);
    };
    click(cx, "testing-new-account");
    write(cx, "name", "Lojista");
    write(cx, "login", "ana@loja.test");
    // No password yet, then a key that is none: nothing is sent.
    click(cx, "testing-save");
    write(cx, "password", "segredo-de-teste");
    write(cx, "totp", "123456");
    click(cx, "testing-save");
    skills.update(cx, |skills, cx| {
        let fields = skills.testing_form.as_ref().unwrap().account.as_ref().unwrap();
        fields.totp.update(cx, |input, cx| input.set_text("GEZD GNBV", cx));
    });
    let saved = format!("{local}\n## Account: Lojista\n");
    std::fs::write(folder.join("testing.md"), saved).unwrap();
    click(cx, "testing-save");
    cx.run_until_parked();
    assert!(cx.update(|_, cx| skills.read(cx).testing_form.is_none()));
    // It is tried where the project says, whatever the task tested before.
    let asked: std::rc::Rc<std::cell::RefCell<String>> = Default::default();
    let heard = asked.clone();
    let _events = cx.update(|_, cx| {
        cx.subscribe(&skills, move |_, event: &super::SkillsEvent, _| {
            if let super::SkillsEvent::AskAgent { text, .. } = event {
                *heard.borrow_mut() = text.clone();
            }
        })
    });
    click(cx, "testing-sign-in");
    assert!(asked.borrow().contains("“Local” (localhost:3000)"), "{}", asked.borrow());

    // Edited with the secrets left alone.
    click(cx, "testing-edit");
    skills.read_with(cx, |skills, cx| {
        let fields = skills.testing_form.as_ref().unwrap().account.as_ref().unwrap();
        assert_eq!(fields.password.read(cx).text(), "");
        assert_eq!(fields.login.read(cx).text(), "ana@loja.test");
    });
    click(cx, "testing-save");
    cx.run_until_parked();
    skills.update(cx, |skills, cx| skills.delete_testing(super::testing::Kind::Account, "Lojista", cx));
    cx.run_until_parked();
    let seen = server.join().unwrap();
    let bodies: Vec<serde_json::Value> = seen
        .iter()
        .map(|(_, body)| serde_json::from_str(body).unwrap())
        .collect();
    assert_eq!(bodies[0]["account"]["sites"][0], "localhost:3000", "the project's own");
    assert_eq!(bodies[0]["account"]["password"], "segredo-de-teste");
    assert_eq!(bodies[2]["previous"], "Lojista");
    assert_eq!(bodies[2]["account"]["password"], "", "keeps the one there");
    assert_eq!(bodies[4]["name"], "Lojista");
}

/// A published environment: its source, what stays on this computer, and
/// that a live one keeps nothing.
#[gpui::test]
fn a_published_environment_keeps_its_header_and_leave_out_of_the_file(cx: &mut TestAppContext) {
    use super::environment::Source;
    let dir = checkout();
    let root = dir.path().to_string_lossy().into_owned();
    let folder = dir.path().join(".devcommandcenter");
    std::fs::create_dir_all(&folder).unwrap();
    let written = "## Environment: Homologação\n\n- github-deploy: Preview\n- type: test\n";
    std::fs::write(folder.join("testing.md"), written).unwrap();
    let (skills, cx) = open(Some(root.clone()), cx);
    click(cx, "skills-section-4");
    const LIST: &str = "/api/v1/testing/environments";
    let kept = r#"{"environments":[{"name":"Homologação","header":"x-pass","unasked":true}]}"#;
    let ok = r#"{"ok":true}"#;
    let (port, server) = fake_desktop_routes(vec![
        ("/api/v1/testing/environments/save", 200, ok.into()),
        (LIST, 200, kept.into()),
        ("/api/v1/testing/environments/save", 200, ok.into()),
        (LIST, 200, kept.into()),
        ("/api/v1/testing/environments/delete", 200, ok.into()),
    ]);
    cx.update(|_, cx| skills.update(cx, |skills, _| skills.set_api(DesktopApi::new(port, "k"))));
    let header = |cx: &mut VisualTestContext, text: &str| {
        skills.update(cx, |skills, cx| {
            let form = skills.testing_form.as_ref().unwrap();
            let input = form.published.as_ref().unwrap().header.clone();
            input.update(cx, |input, cx| input.set_text(text, cx));
        });
    };
    click(cx, "testing-edit");
    skills.read_with(cx, |skills, _| {
        assert_eq!(skills.testing_form.as_ref().unwrap().source, Source::Deploy);
    });
    header(cx, "sem valor");
    click(cx, "testing-unasked");
    click(cx, "testing-save");
    assert!(cx.update(|_, cx| skills.read(cx).testing_form.is_some()), "no header");
    header(cx, "x-pass: segredo");
    click(cx, "testing-save");
    cx.run_until_parked();
    assert!(cx.update(|_, cx| skills.read(cx).testing_form.is_none()));
    // A live site keeps none of it.
    click(cx, "testing-edit");
    click(cx, "testing-is-test");
    assert!(cx.debug_bounds("testing-unasked").is_none());
    click(cx, "testing-save");
    cx.run_until_parked();
    skills.update(cx, |skills, cx| {
        skills.delete_testing(super::testing::Kind::Environment, "Homologação", cx)
    });
    cx.run_until_parked();
    let bodies: Vec<serde_json::Value> = server
        .join()
        .unwrap()
        .iter()
        .map(|(_, body)| serde_json::from_str(body).unwrap())
        .collect();
    assert_eq!(bodies[0]["environment"]["address"]["environment"], "Preview");
    assert_eq!(bodies[0]["kept"]["header"], "x-pass: segredo");
    assert_eq!(bodies[0]["kept"]["unasked"], true);
    assert_eq!(bodies[1]["environments"][0]["name"], "Homologação");
    assert_eq!(bodies[2]["environment"]["production"], true);
    assert_eq!(bodies[2]["kept"]["unasked"], false);
    assert_eq!(bodies[2]["kept"]["forgetHeader"], true);
    assert_eq!(bodies[4]["name"], "Homologação");
}

/// Two projects, one with two tasks and one with none.
#[gpui::test]
fn the_page_follows_the_open_task_and_a_draft_holds_it(cx: &mut TestAppContext) {
    let (one, two, bare) = (checkout(), checkout(), checkout());
    let [one, two, bare] = [&one, &two, &bare].map(|dir| dir.path().to_string_lossy().into_owned());
    let (skills, cx) = open(None, cx);
    let places = SkillPlaces {
        projects: vec![project("/app"), project(&bare)],
        tasks: vec![task("t-1", "/app", &one), task("t-2", "/app", &two)],
    };
    skills.update(cx, |skills, cx| {
        skills.set_places(places.clone(), cx);
        skills.enter(Some("t-2".into()), cx);
    });
    cx.run_until_parked();
    let place = |cx: &mut VisualTestContext| {
        skills.read_with(cx, |skills, _| (skills.root.clone(), skills.task.clone()))
    };
    assert_eq!(place(cx), (Some(two.clone()), Some("t-2".into())));
    // A draft: the page stays there though another task was opened.
    click(cx, "skills-edit");
    skills.update(cx, |skills, cx| skills.enter(Some("t-1".into()), cx));
    cx.run_until_parked();
    assert_eq!(place(cx).1, Some("t-2".into()));
    // Another section and back: still being written.
    click(cx, "skills-section-1");
    click(cx, "skills-section-0");
    assert!(cx.debug_bounds("skills-form").is_some());
    click(cx, "skills-cancel");
    skills.update(cx, |skills, cx| skills.enter(Some("t-1".into()), cx));
    cx.run_until_parked();
    assert_eq!(place(cx), (Some(one), Some("t-1".into())));
    // Its task finished: the project's next one takes the writes.
    skills.update(cx, |skills, cx| {
        let mut places = places.clone();
        places.tasks.remove(0);
        skills.set_places(places, cx);
    });
    cx.run_until_parked();
    assert_eq!(place(cx), (Some(two), Some("t-2".into())));
    // A project with no task is read from its own folder, never written.
    skills.update(cx, |skills, cx| {
        skills.set_places(
            SkillPlaces {
                projects: vec![project(&bare)],
                tasks: vec![],
            },
            cx,
        )
    });
    cx.run_until_parked();
    assert_eq!(place(cx), (Some(bare), None));
    assert!(cx.debug_bounds("skills-read-only").is_some());
    assert!(cx.debug_bounds("skills-card-0").is_some());
    click(cx, "skills-edit");
    assert!(skills.read_with(cx, |skills, _| skills.form.is_none()));
}

/// A test account goes to a machine only after the person sees what goes.
#[gpui::test]
fn an_account_is_sent_to_a_machine_only_after_the_ok(cx: &mut TestAppContext) {
    use crate::data::test_copies::{Copy, CopyKind};
    let dir = checkout();
    let root = dir.path().to_string_lossy().into_owned();
    let folder = dir.path().join(".devcommandcenter");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("testing.md"), "## Account: Lojista\n").unwrap();
    let (skills, cx) = open(Some(root.clone()), cx);
    click(cx, "skills-section-4");
    let copies = |state: &str| {
        let body = format!(
            r#"{{"accounts":[],"machines":[{{"id":"m-1","name":"VPS","online":true,"old":false,"accounts":{{"Lojista":"{state}"}},"environments":{{}}}}]}}"#
        );
        ("/api/v1/testing/machines", 200, body)
    };
    const SEND: &str = "/api/v1/machines/m-1/test-secrets";
    let ok = || (SEND, 200, r#"{"ok":true}"#.to_string());
    let (port, server) =
        fake_desktop_routes(vec![ok(), copies("sent"), ok(), copies("none")]);
    skills.update(cx, |skills, cx| {
        skills.set_api(DesktopApi::new(port, "k"));
        skills.accounts = vec![dcc_infra::test_accounts::AccountSummary {
            name: "Lojista".into(),
            kept: true,
            login: "ana@loja.test".into(),
            has_totp: true,
            sites: vec!["http://localhost:3000".into()],
        }];
        skills.show_copies(serde_json::from_str(&copies("none").2).unwrap(), None);
        cx.notify();
    });
    let press = |cx: &mut VisualTestContext, id: &'static str| {
        cx.run_until_parked();
        click(cx, id);
        cx.run_until_parked();
    };
    let state = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        skills.read_with(cx, |skills, _| {
            skills.copies.read.machines[0].of(CopyKind::Account, "Lojista")
        })
    };
    press(cx, "testing-send-m-1");
    assert!(cx.debug_bounds("testing-send-dialog").is_some());
    press(cx, "testing-send-cancel");
    assert!(cx.debug_bounds("testing-send-dialog").is_none());
    assert_eq!(state(cx), Copy::None, "nothing went");
    press(cx, "testing-send-m-1");
    press(cx, "testing-send-confirm");
    assert_eq!(state(cx), Copy::Sent);
    press(cx, "testing-remove-m-1");
    assert_eq!(state(cx), Copy::None);

    let sent = server.join().unwrap();
    let body = |at: usize| serde_json::from_str::<serde_json::Value>(&sent[at].1).unwrap();
    assert_eq!((body(0)["act"].clone(), body(2)["act"].clone()), ("send".into(), "remove".into()));
    assert_eq!(body(0)["name"], "Lojista");
    assert!(body(0)["workspaceId"].is_string());
}
