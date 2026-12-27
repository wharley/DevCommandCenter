//! "Onde mora", headlessly: each computer keeps its own choices, and the
//! agent is made on the one marked.

use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, WindowAppearance};

use super::super::editor::EditorEvent;
use super::super::editor_role::blank_agent;
use super::*;
use crate::screens::composer::picker_host::ModelPickerHost;
use crate::test_support::{desktop_done, fake_desktop_routes};
use crate::theme::{Theme, ThemePreference};

fn mate(id: &str, name: &str) -> Teammate {
    (id.into(), name.into(), blank_agent().avatar)
}

fn computers() -> Vec<Computer> {
    vec![
        Computer {
            name: "Este Mac".into(),
            projects: vec![("p-mac".into(), "Shop".into())],
            ..Computer::default()
        },
        Computer {
            machine: Some("vps".into()),
            name: "VPS Exemplo".into(),
            projects: vec![("p-vps".into(), "Checkout".into())],
            teammates: vec![mate("dev@vps", "Backend")],
            engine: (Some("codex".into()), Some("m-vps".into())),
            ..Computer::default()
        },
        Computer {
            machine: Some("casa".into()),
            name: "Servidor de casa".into(),
            ready: Ready::Away,
            ..Computer::default()
        },
    ]
}

fn form(
    computers: Vec<Computer>,
    cx: &mut TestAppContext,
) -> (Entity<AgentEditor>, &mut VisualTestContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    let (editor, cx) = cx.add_window_view(|window, cx| {
        AgentEditor::new(blank_agent(), Vec::new(), window, cx)
            .with_projects(vec![("p-mac".into(), "Shop".into())])
            .with_teammates(vec![mate("dev", "Backend")])
            .with_computers(computers, None)
    });
    cx.simulate_resize(gpui::size(px(1100.0), px(2400.0)));
    cx.run_until_parked();
    (editor, cx)
}

fn click(selector: &'static str, cx: &mut VisualTestContext) {
    let at = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(at.center(), Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn without_a_machine_the_form_does_not_ask_where(cx: &mut TestAppContext) {
    let (_, cx) = form(computers().into_iter().take(1).collect(), cx);
    assert!(cx.debug_bounds("agent-editor").is_some());
    assert!(cx.debug_bounds("agent-place").is_none());
    assert!(cx.debug_bounds("agent-sheet-computer").is_none());
}

#[gpui::test]
fn each_computer_keeps_what_was_picked_for_it(cx: &mut TestAppContext) {
    let (editor, cx) = form(computers(), cx);
    editor.update(cx, |editor, _| {
        editor.projects = vec!["p-mac".into()];
        editor.projects_chosen = true;
        editor.account_id = Some("acc-mac".into());
    });
    click("agent-place-1", cx);
    editor.update(cx, |editor, cx| {
        assert_eq!(editor.home_name(), Some("VPS Exemplo"));
        // Nothing of this computer goes along.
        assert_eq!(
            editor.project_options,
            [("p-vps".into(), "Checkout".into())]
        );
        assert!(editor.projects.is_empty() && !editor.projects_chosen);
        assert_eq!(editor.account_id, None);
        assert_eq!(editor.model.as_deref(), Some("m-vps"));
        assert_eq!(editor.teammates[0].0, "dev@vps");
        // Its models are not offered before they are read there.
        use crate::screens::composer::picker_host::ModelPickerHost;
        assert!(editor.picker_catalog().is_none());
        editor.projects = vec!["p-vps".into()];
        cx.notify();
    });
    assert!(cx.debug_bounds("agent-sheet-computer").is_some());
    // One that does not answer is not picked.
    click("agent-place-2", cx);
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.home.machine.as_deref(), Some("vps"))
    });
    click("agent-place-0", cx);
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.home.machine, None);
        assert_eq!(editor.projects, ["p-mac"]);
        assert!(editor.projects_chosen);
        assert_eq!(editor.account_id.as_deref(), Some("acc-mac"));
        assert_eq!(editor.teammates[0].0, "dev");
    });
    click("agent-place-1", cx);
    editor.read_with(cx, |editor, _| assert_eq!(editor.projects, ["p-vps"]));
}

#[gpui::test]
fn the_agent_is_made_on_the_computer_marked(cx: &mut TestAppContext) {
    let (port, desktop) = fake_desktop_routes(vec![
        (
            "/api/v1/machines/vps/proxy/api/v1/mobile/catalog?own=1",
            200,
            r#"{"providers":[]}"#.into(),
        ),
        (
            "/api/v1/machines/vps/proxy/api/v1/provider-accounts",
            200,
            r#"{"accounts":[]}"#.into(),
        ),
        (
            "/api/v1/machines/vps/proxy/api/v1/agents/form",
            200,
            r#"{"projects":[{"projectId":"p-vps","folders":{"top":[],"apps":[],"workflows":false},"skills":[["deploy","Publica"]]}]}"#.into(),
        ),
        (
            "/api/v1/machines/vps/proxy/api/v1/agents",
            200,
            r#"{"agent":{"id":"a-1"}}"#.into(),
        ),
    ]);
    let (editor, cx) = form(computers(), cx);
    let made = std::rc::Rc::new(std::cell::RefCell::new(None));
    let sink = made.clone();
    cx.update(|_, cx| {
        cx.subscribe(&editor, move |_, event, _| {
            if let EditorEvent::Created(id) = event {
                *sink.borrow_mut() = Some(id.clone());
            }
        })
        .detach()
    });
    editor.update(cx, |editor, _| {
        editor.api = Some(DesktopApi::new(port, "k"));
    });
    click("agent-place-1", cx);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !editor.read_with(cx, |editor, _| editor.home.read) {
        assert!(std::time::Instant::now() < deadline, "the form never read");
        std::thread::sleep(std::time::Duration::from_millis(20));
        cx.run_until_parked();
    }
    editor.update(cx, |editor, cx| {
        assert_eq!(editor.skill_options, [("deploy".into(), "Publica".into())]);
        editor
            .name
            .update(cx, |input, cx| input.set_text("Backend 2", cx));
        editor.projects = vec!["p-vps".into()];
        editor.projects_chosen = true;
        editor.may_call = vec!["dev@vps".into()];
        cx.notify();
    });
    cx.run_until_parked();
    click("agent-editor-save", cx);
    assert!(desktop_done(&desktop, || cx.run_until_parked()));
    cx.run_until_parked();
    let asked = desktop.join().unwrap();
    let (request, body) = asked.last().unwrap();
    assert_eq!(request, "POST /api/v1/machines/vps/proxy/api/v1/agents");
    let body: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(body["projects"], serde_json::json!(["p-vps"]));
    // The machine is told its own ids.
    assert_eq!(body["mayCall"], serde_json::json!(["dev"]));
    assert_eq!(made.borrow().as_deref(), Some("a-1@vps"));
}

#[gpui::test]
fn a_machine_never_says_it_follows_this_computers_composer(cx: &mut TestAppContext) {
    let (editor, cx) = form(computers(), cx);
    editor.update(cx, |editor, cx| {
        editor.home.machine = Some("vps".into());
        editor.home.read = false;
        assert_eq!(editor.summary(cx), "Lendo os modelos…");
        // Read, and no provider is ready there.
        editor.home.read = true;
        assert_eq!(editor.summary(cx), "Modelo padrão da máquina");
        editor.provider_id = Some("codex".into());
        editor.model = Some("m-vps".into());
        assert_eq!(editor.summary(cx), "m-vps");
        let line = editor.picker_hidden_line(1).unwrap();
        assert!(line.contains("VPS Exemplo") && line.contains("Máquinas"));

        editor.home.machine = None;
        assert!(editor.picker_hidden_line(1).is_none());
    });
}
