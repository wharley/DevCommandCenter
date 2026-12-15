//! "Novo agente" on one sheet (`editor_new`): the code team and the
//! templates' folders.

use gpui::{Modifiers, TestAppContext, WindowAppearance};

use super::editor::AgentEditor;
use super::editor_role::blank_agent;
use crate::theme::{Theme, ThemePreference};

#[gpui::test]
fn the_code_team_makes_only_the_members_missing(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    let (port, desktop) = crate::test_support::fake_desktop_answers(vec![
        (200, r#"{"agent":{"id":"a-front"}}"#.into()),
        (200, r#"{"agent":{"id":"a-qa"}}"#.into()),
    ]);
    let (editor, cx) = cx.add_window_view(|window, cx| {
        let backend = blank_agent().avatar;
        AgentEditor::new(blank_agent(), Vec::new(), window, cx)
            .with_projects(vec![("p-shop".into(), "Shop".into())])
            .with_project_folders(vec![("p-shop".into(), shop_folders())])
            .with_teammates(vec![("a-back".into(), "Backend".into(), backend)])
    });
    cx.simulate_resize(gpui::size(gpui::px(1100.0), gpui::px(2400.0)));
    cx.run_until_parked();
    let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
        let at = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector}"));
        cx.simulate_click(at.center(), Modifiers::none());
        cx.run_until_parked();
    };
    editor.update(cx, |editor, cx| {
        editor.team = true;
        cx.notify();
    });
    cx.run_until_parked();
    // Backend is there already: Frontend and QA are made.
    editor.read_with(cx, |editor, cx| {
        assert_eq!(editor.team_missing(cx), ["frontend", "qa"]);
        // The members bring their names: only the projects are missing.
        assert_eq!(editor.missing(cx), [super::editor_role::Missing::Projects]);
    });
    editor.update(cx, |editor, _| {
        editor.projects = vec!["p-shop".into()];
        editor.projects_chosen = true;
        editor.auto_start_tasks = true;
    });
    editor.update(cx, |editor, _| {
        editor.api = Some(crate::data::desktop_api::DesktopApi::new(port, "k"));
    });
    click(cx, "agent-editor-save");
    assert!(
        crate::test_support::desktop_done(&desktop, || cx.run_until_parked()),
        "the desktop never got both calls"
    );
    let seen = desktop.join().unwrap();
    let bodies: Vec<serde_json::Value> = seen
        .iter()
        .map(|(_, body)| serde_json::from_str(body).unwrap())
        .collect();
    assert_eq!(bodies[0]["name"], "Frontend");
    assert_eq!(bodies[0]["avatar"]["shape"], "drop");
    // Each with its own part of the shop; QA has no folder of its kind.
    assert_eq!(bodies[0]["paths"], serde_json::json!(["apps/web/**"]));
    assert_eq!(bodies[1]["paths"], serde_json::json!([]));
    assert_eq!(bodies[1]["name"], "QA");
    assert_eq!(bodies[1]["role"], "Testa e confere as mudanças, com prova");
    assert!(
        bodies[1]["extraInstructions"]
            .as_str()
            .unwrap()
            .contains("never fix")
    );
    for body in &bodies {
        assert_eq!(body["projects"], serde_json::json!(["p-shop"]));
        assert_eq!(body["autoStartTasks"], true);
    }
}

fn shop_folders() -> dcc_core::domain::agent_suggestions::ProjectFolders {
    dcc_core::domain::agent_suggestions::ProjectFolders {
        top: vec!["apps".into(), "api".into()],
        apps: vec!["web".into()],
        workflows: false,
    }
}

#[gpui::test]
fn a_template_fills_its_folders_and_what_the_person_typed_stays(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    let site = dcc_core::domain::agent_suggestions::ProjectFolders {
        top: vec!["web".into()],
        ..Default::default()
    };
    let (editor, cx) = cx.add_window_view(|window, cx| {
        AgentEditor::new(blank_agent(), Vec::new(), window, cx)
            .with_projects(vec![
                ("p-shop".into(), "Shop".into()),
                ("p-site".into(), "Site".into()),
            ])
            .with_project_folders(vec![
                ("p-shop".into(), shop_folders()),
                ("p-site".into(), site),
            ])
    });
    cx.run_until_parked();
    let paths = |cx: &mut gpui::VisualTestContext| {
        editor.read_with(cx, |editor, cx| editor.paths.read(cx).text().to_string())
    };
    // Every project: the frontend of both.
    editor.update(cx, |editor, cx| editor.apply_template(Some("frontend"), cx));
    assert_eq!(paths(cx), "apps/web/**, web/**");
    // One project picked: its folders only; Backend, its own.
    editor.update(cx, |editor, cx| {
        editor.toggle_project("p-shop");
        editor.fill_paths(cx);
    });
    assert_eq!(paths(cx), "apps/web/**");
    editor.update(cx, |editor, cx| editor.apply_template(Some("backend"), cx));
    assert_eq!(paths(cx), "api/**");
    // Typed by the person: another template leaves it.
    editor.update(cx, |editor, cx| {
        editor
            .paths
            .update(cx, |input, cx| input.set_text("packages/api/**", cx));
        editor.apply_template(Some("frontend"), cx);
    });
    assert_eq!(paths(cx), "packages/api/**");
}
