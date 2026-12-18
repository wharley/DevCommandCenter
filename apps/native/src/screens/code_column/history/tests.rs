//! "Histórico" driven headlessly over a real checkout.

use dcc_core::domain::git_history::LogScope;
use gpui::{TestAppContext, WindowAppearance};

use super::super::{CodeColumn, CodeColumnEvent, CodeColumnTab, Loaded};
use crate::test_support::{git, git_checkout};
use crate::theme::{Theme, ThemePreference};

fn open(cx: &mut TestAppContext) -> (gpui::Entity<CodeColumn>, &mut gpui::VisualTestContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    cx.add_window_view(|_, cx| CodeColumn::new(CodeColumnTab::Files, cx))
}

fn commit(dir: &std::path::Path, file: &str, text: &str, message: &str) {
    std::fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", message]);
}

fn subjects(column: &CodeColumn) -> Vec<String> {
    column
        .history
        .rows
        .iter()
        .map(|row| {
            row.commit
                .as_ref()
                .map_or("<uncommitted>".to_string(), |c| c.subject.clone())
        })
        .collect()
}

#[gpui::test]
fn the_tab_lists_the_line_with_the_uncommitted_row_and_follows_head(cx: &mut TestAppContext) {
    let repo = git_checkout(&[("a.txt", "one\n")]);
    commit(repo.path(), "a.txt", "two\n", "feat: two");
    git(repo.path(), &["checkout", "-q", "-b", "task"]);
    commit(repo.path(), "b.txt", "b\n", "fix: b");
    git(repo.path(), &["checkout", "-q", "-b", "other", "main"]);
    commit(repo.path(), "c.txt", "c\n", "feat: elsewhere");
    git(repo.path(), &["checkout", "-q", "task"]);
    let root = repo.path().to_string_lossy().into_owned();
    let (column, cx) = open(cx);
    column.update(cx, |column, cx| {
        column.set_root(Some(root.clone()), cx);
        column.set_tab(CodeColumnTab::History, cx);
    });
    cx.run_until_parked();
    column.update(cx, |column, _| {
        assert_eq!(column.history.state, Loaded::Ready(()));
        assert_eq!(subjects(column), ["fix: b", "feat: two", "first"]);
        assert!(column.history.graph());
    });
    // Work not committed puts its row on top, on the task's lane.
    std::fs::write(repo.path().join("a.txt"), "three\n").unwrap();
    column.update(cx, |column, cx| column.read_now(cx));
    cx.run_until_parked();
    column.update(cx, |column, _| {
        assert_eq!(subjects(column)[0], "<uncommitted>");
        assert_eq!(
            column.history.rows[0].graph.node,
            column.history.rows[1].graph.node
        );
    });
    // A commit moves HEAD: the next status reads the list again.
    git(repo.path(), &["add", "-A"]);
    git(repo.path(), &["commit", "-q", "-m", "fix: three"]);
    column.update(cx, |column, cx| column.read_now(cx));
    cx.run_until_parked();
    column.update(cx, |column, _| {
        assert_eq!(subjects(column)[0], "fix: three");
    });
    // Every branch shows the other line too.
    column.update(cx, |column, cx| column.set_history_scope(LogScope::All, cx));
    cx.run_until_parked();
    column.update(cx, |column, _| {
        assert!(subjects(column).contains(&"feat: elsewhere".to_string()));
        assert!(column.history.lanes >= 2);
    });
}

#[gpui::test]
fn search_and_a_files_history_are_flat_and_a_row_opens_its_commit(cx: &mut TestAppContext) {
    let repo = git_checkout(&[("a.txt", "one\n")]);
    commit(repo.path(), "b.txt", "b\n", "feat: payload vazio");
    commit(repo.path(), "a.txt", "two\n", "fix: a");
    let root = repo.path().to_string_lossy().into_owned();
    let (column, cx) = open(cx);
    column.update(cx, |column, cx| {
        column.set_root(Some(root.clone()), cx);
        column.set_tab(CodeColumnTab::History, cx);
    });
    cx.run_until_parked();
    column.update(cx, |column, cx| {
        column.history.search = "payload".into();
        column.load_history(cx);
    });
    cx.run_until_parked();
    column.update(cx, |column, cx| {
        assert_eq!(subjects(column), ["feat: payload vazio"]);
        assert!(!column.history.graph());
        column.history.search = "nada disso".into();
        column.load_history(cx);
    });
    cx.run_until_parked();
    column.update(cx, |column, cx| {
        assert!(column.history.rows.is_empty());
        column.clear_history_search(cx);
    });
    cx.run_until_parked();
    column.update(cx, |column, cx| {
        assert_eq!(subjects(column).len(), 3);
        column.show_file_history(Some("a.txt".into()), cx);
    });
    cx.run_until_parked();
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&column, move |_, event: &CodeColumnEvent, _| {
            seen.borrow_mut().push(event.clone())
        })
        .detach()
    });
    column.update(cx, |column, cx| {
        assert_eq!(subjects(column), ["fix: a", "first"]);
        column.move_history_selection(1, cx);
        column.move_history_selection(1, cx);
        let index = column.history.selected_index().unwrap();
        assert_eq!(index, 1);
        column.open_history_row(index, cx);
    });
    let sha = column.read_with(cx, |column, _| {
        column.history.rows[1].commit.as_ref().unwrap().sha.clone()
    });
    assert_eq!(
        events.borrow().as_slice(),
        [CodeColumnEvent::OpenCommit { root, sha }]
    );
}

#[gpui::test]
fn the_history_tab_draws_its_rows(cx: &mut TestAppContext) {
    let repo = git_checkout(&[("a.txt", "one\n")]);
    commit(repo.path(), "a.txt", "two\n", "fix: a");
    let root = repo.path().to_string_lossy().into_owned();
    let (column, cx) = open(cx);
    column.update(cx, |column, cx| {
        column.set_root(Some(root), cx);
        column.set_tab(CodeColumnTab::History, cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-history").is_some());
    column.update(cx, |column, _| {
        assert!(column.history.input.is_some(), "the search field is made");
    });
}

#[gpui::test]
fn a_machine_tasks_history_is_asked_of_the_machine_never_this_macs_disk(cx: &mut TestAppContext) {
    // The same folder exists here: a machine task must still not read it.
    let repo = git_checkout(&[("a.txt", "one\n")]);
    commit(repo.path(), "a.txt", "two\n", "fix: only on this Mac");
    let here = repo.path().to_string_lossy().into_owned();
    let (column, cx) = open(cx);
    column.update(cx, |column, cx| {
        column.set_root(Some(format!("dcc-machine://m-1{here}")), cx);
        column.set_tab(CodeColumnTab::History, cx);
    });
    cx.run_until_parked();
    column.update(cx, |column, _| {
        let place = column.place().expect("the task's place");
        assert_eq!(place.machine.as_deref(), Some("m-1"));
        assert_eq!(place.root, here);
        // No machine answers in tests: the read fails, nothing from the disk.
        assert!(subjects(column).is_empty());
        assert!(matches!(column.history.state, Loaded::Failed(_)));
    });
}
