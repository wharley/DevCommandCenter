//! A conversation without a project on the list: its lines, its menu and its
//! deletion.

use gpui::{Modifiers, TestAppContext, VisualTestContext, WindowAppearance, px, size};

use super::conversation_menu::Started;
use super::dialogs::SidebarDialog;
use super::{Sidebar, conversation_menu};
use crate::data::desktop_api::DesktopApi;
use crate::data::loader::SidebarData;
use crate::data::tasks::{TaskStatus, TaskSummary};
use crate::test_support::fake_desktop;
use crate::theme::{Theme, ThemePreference};
use crate::ui::MenuEntry;

fn conversation(root: &str) -> TaskSummary {
    let mut task = TaskSummary::test("c");
    task.project_id = "dcc-conversation-1".into();
    task.name = "Ideias para o nome da empresa".into();
    task.root_path = root.into();
    task
}

fn open(
    cx: &mut TestAppContext,
    task: TaskSummary,
) -> (gpui::Entity<Sidebar>, &mut VisualTestContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
    });
    let seen = tempfile::tempdir().unwrap().path().join("seen.json");
    let (sidebar, cx) = cx.add_window_view(|_, cx| Sidebar::new(false, false, false, seen, cx));
    let data = SidebarData {
        tasks: vec![task],
        ..SidebarData::default()
    };
    sidebar.update(cx, |sidebar, cx| sidebar.apply_for_tests(data, cx));
    cx.simulate_resize(size(px(700.0), px(900.0)));
    draw(cx);
    (sidebar, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

fn labels(
    sidebar: &gpui::Entity<Sidebar>,
    task: &TaskSummary,
    started: Started,
    cx: &mut VisualTestContext,
) -> Vec<String> {
    let entries = cx
        .update(|_, cx| conversation_menu::entries(&sidebar.downgrade(), task, false, started, cx));
    entries
        .iter()
        .filter_map(|entry| match entry {
            MenuEntry::Item(item) => Some(item.text().to_string()),
            _ => None,
        })
        .collect()
}

#[gpui::test]
fn its_row_says_it_has_no_project_and_its_menu_has_nothing_of_git(cx: &mut TestAppContext) {
    let mut task = conversation("/Users/ana/.dcc/conversas/2027-01-01-x-1");
    let (sidebar, cx) = open(cx, task.clone());
    assert!(cx.debug_bounds("task-row-no-project").is_some());
    sidebar.read_with(cx, |sidebar, _| {
        assert!(sidebar.state.watched().is_empty(), "no Git to follow")
    });
    let shown = labels(&sidebar, &task, Started::Idle, cx);
    assert_eq!(shown.len(), 7, "{shown:?}");
    assert_eq!(shown[0], "Fixar conversa");
    assert_eq!(shown[4], "Transformar em projeto…");
    assert_eq!(shown[6], "Apagar");
    assert_eq!(labels(&sidebar, &task, Started::Working, cx).len(), 7);
    // Nothing said yet: no window to follow it in.
    assert_eq!(labels(&sidebar, &task, Started::No, cx).len(), 5);

    // A machine's folder is not on this computer.
    task.root_path = "dcc-machine://m-1/root/.dcc/conversas/x".into();
    assert_eq!(labels(&sidebar, &task, Started::Idle, cx).len(), 6);
    // Done: a new name, its folder, or gone.
    task.status = TaskStatus::Completed;
    assert_eq!(labels(&sidebar, &task, Started::Idle, cx).len(), 2);
}

#[gpui::test]
fn deleting_offers_its_files_only_when_there_are_any(cx: &mut TestAppContext) {
    let root = "/Users/ana/.dcc/conversas/2027-01-01-x-1";
    for (files, offered) in [(0, false), (3, true)] {
        let (port, server) = fake_desktop(format!(
            r#"{{"projectId":"dcc-conversation-1","rootPath":"{root}","files":{files}}}"#
        ));
        let (sidebar, cx) = open(cx, conversation(root));
        sidebar.update(cx, |sidebar, cx| {
            sidebar.terminal_api = Some(DesktopApi::new(port, "k"));
            sidebar.open_delete_task("c", cx);
        });
        draw(cx);
        assert_eq!(
            server.join().unwrap().0,
            "GET /api/v1/conversations/c/folder"
        );
        draw(cx);
        let tick = cx.debug_bounds("delete-conversation-files");
        assert_eq!(tick.is_some(), offered);
        assert_eq!(
            cx.debug_bounds("delete-conversation-path").is_some(),
            offered
        );
        if let Some(tick) = tick {
            let ticked = |sidebar: &mut Sidebar| match &sidebar.dialog {
                Some(SidebarDialog::DeleteConversation(dialog)) => dialog.takes_files(),
                _ => panic!("the dialog"),
            };
            sidebar.update(cx, |sidebar, _| assert!(!ticked(sidebar), "they stay"));
            cx.simulate_click(tick.center(), Modifiers::none());
            sidebar.update(cx, |sidebar, _| assert!(ticked(sidebar)));
        }
    }
}

#[gpui::test]
fn it_becomes_a_project_with_the_name_given(cx: &mut TestAppContext) {
    let root = "/Users/ana/.dcc/conversas/2027-01-01-planilha-vps-4f2a9c1e";
    let (port, server) = fake_desktop(r#"{"projectId":"p"}"#.into());
    let (sidebar, cx) = open(cx, conversation(root));
    let named = |sidebar: &Sidebar, cx: &gpui::App| match &sidebar.dialog {
        Some(SidebarDialog::MakeProject(dialog)) => Some(dialog.name.read(cx).text().to_string()),
        _ => None,
    };
    sidebar.update_in(cx, |sidebar, window, cx| {
        sidebar.terminal_api = Some(DesktopApi::new(port, "k"));
        sidebar.open_make_project("c", window, cx);
    });
    draw(cx);
    assert!(cx.debug_bounds("make-project-name").is_some());
    sidebar.read_with(cx, |sidebar, cx| {
        assert_eq!(named(sidebar, cx).as_deref(), Some("planilha-vps"));
    });
    // Typing at once takes the suggestion's place.
    cx.simulate_input("vps");
    sidebar.update(cx, |sidebar, cx| {
        assert_eq!(named(sidebar, cx).as_deref(), Some("vps"));
        let Some(SidebarDialog::MakeProject(dialog)) = &sidebar.dialog else {
            panic!("the dialog")
        };
        let name = dialog.name.clone();
        name.update(cx, |input, cx| input.set_text("  ".to_string(), cx));
        sidebar.confirm_make_project(cx);
        assert!(sidebar.dialog.is_some(), "it needs a name");
        name.update(cx, |input, cx| input.set_text("Clientes".to_string(), cx));
        sidebar.confirm_make_project(cx);
    });
    cx.run_until_parked();
    let (asked, body) = server.join().unwrap();
    assert_eq!(asked, "POST /api/v1/conversations/c/project");
    assert!(body.contains("Clientes"), "{body}");
    draw(cx);
    sidebar.update(cx, |sidebar, _| assert!(sidebar.dialog.is_none()));
}
