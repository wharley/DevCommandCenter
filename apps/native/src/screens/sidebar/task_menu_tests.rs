//! The right click on a task: its own actions over its project's, and what
//! a floating task means for the list.

use gpui::{AppContext, TestAppContext, WindowAppearance};

use super::{Sidebar, task_menu};
use crate::data::foreground;
use crate::data::loader::SidebarData;
use crate::data::tasks::{TaskStatus, TaskSummary};
use crate::theme::{Theme, ThemePreference};

fn sidebar(cx: &mut TestAppContext, tasks: Vec<TaskSummary>) -> gpui::Entity<Sidebar> {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
    });
    let seen = tempfile::tempdir().unwrap().path().join("seen.json");
    let sidebar = cx.new(|cx| Sidebar::new(false, false, false, seen, cx));
    cx.run_until_parked();
    let data = SidebarData {
        tasks,
        ..SidebarData::default()
    };
    sidebar.update(cx, |sidebar, cx| sidebar.apply_for_tests(data, cx));
    sidebar
}

#[gpui::test]
fn only_a_listed_task_offers_its_actions(cx: &mut TestAppContext) {
    let sidebar = sidebar(cx, vec![]);
    let count = |status, cx: &mut TestAppContext| {
        let mut task = TaskSummary::test("t");
        task.status = status;
        cx.update(|cx| task_menu::entries(&sidebar.downgrade(), &task, false, cx).len())
    };
    assert_eq!(count(TaskStatus::Ready, cx), 3);
    assert_eq!(count(TaskStatus::Completed, cx), 0);
    assert_eq!(count(TaskStatus::Archived, cx), 0);
}

#[gpui::test]
fn a_task_floats_with_its_own_title(cx: &mut TestAppContext) {
    let mut task = TaskSummary::test("t");
    task.name = "Botão de pagar some".into();
    let sidebar = sidebar(cx, vec![task]);
    sidebar.read_with(cx, |sidebar, cx| {
        let seed = sidebar.seed_of("t", cx).unwrap();
        assert_eq!((seed.task.as_str(), seed.machine), ("t", None));
        assert_eq!(seed.title, "Botão de pagar some");
        assert!(sidebar.seed_of("gone", cx).is_none());
    });
}

#[gpui::test]
fn a_completed_task_floats_no_more(cx: &mut TestAppContext) {
    use crate::screens::float_chat::Seed;
    let sidebar = sidebar(cx, vec![TaskSummary::test("a"), TaskSummary::test("b")]);
    for id in ["a", "b"] {
        let seed = Seed {
            task: id.into(),
            ..Seed::default()
        };
        cx.update(|cx| crate::app::float_chat::open(seed, None, cx));
    }
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| foreground::floating_tasks(cx).len()), 2);
    let mut done = TaskSummary::test("a");
    done.status = TaskStatus::Completed;
    let data = SidebarData {
        tasks: vec![done, TaskSummary::test("b")],
        ..SidebarData::default()
    };
    sidebar.update(cx, |sidebar, cx| sidebar.apply_for_tests(data, cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| foreground::floating_tasks(cx)), ["b"]);
}
