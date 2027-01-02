//! The projects of a multi-project task over real checkouts: the list and
//! what a click shows, and "Entregar os N", one that stops included.

use gpui::{Modifiers, TestAppContext, VisualTestContext};
use serde_json::Value;

use super::batch::{Outcome, Stage};
use super::{TaskProject, TaskProjects};
use crate::data::git_watch::{DiffTotals, GitSnapshot};
use crate::data::project_delivery;
use crate::screens::code_column::delivery::tests::{open, requests};
use crate::test_support::{git, git_checkout};
use dcc_core::domain::workspace_git::WorkspaceGitStatusOutput;

const OTHER_PREPARE: &str = "/api/v1/workspaces/w-2/delivery/prepare-commit";
const OTHER_REQUEST: &str = "/api/v1/workspaces/w-2/delivery/request";
const PREPARE: &str = "/api/v1/workspaces/w-1/delivery/prepare-commit";
const REQUEST: &str = "/api/v1/workspaces/w-1/delivery/request";

/// A worktree on its own branch with one file waiting for a commit.
fn changed_checkout(file: &str) -> tempfile::TempDir {
    let dir = git_checkout(&[(file, "one\n")]);
    // A place to be sent to, else there is nothing to deliver.
    git(dir.path(), &["init", "-q", "--bare", ".git/there"]);
    git(dir.path(), &["remote", "add", "origin", ".git/there"]);
    git(dir.path(), &["push", "-q", "origin", "main"]);
    git(dir.path(), &["checkout", "-q", "-b", "feat"]);
    std::fs::write(dir.path().join(file), "one\ntwo\n").unwrap();
    git(dir.path(), &["add", "-A"]);
    dir
}

fn read(root: &std::path::Path) -> GitSnapshot {
    let status: WorkspaceGitStatusOutput =
        dcc_infra::workspace_git::read_workspace_git_status(&root.to_string_lossy()).unwrap();
    GitSnapshot {
        git: Some(status),
        pr: None,
        committed: Some(DiffTotals::default()),
        git_at: Some(1),
        pr_at: Some(1),
        diff_at: Some(1),
        imported_branch: None,
    }
}

fn project(id: &str, name: &str, root: &std::path::Path) -> TaskProject {
    let root_path = root.to_string_lossy().into_owned();
    TaskProject {
        id: id.into(),
        name: name.into(),
        icon: None,
        color: None,
        seed: root_path.clone(),
        root_path: root_path.clone(),
        worktree_path: Some(root_path),
        branch: "feat".into(),
        delivery: project_delivery::of("feat", &read(root)),
    }
}

fn two(first: &std::path::Path, second: &std::path::Path) -> TaskProjects {
    TaskProjects {
        task_id: "w-1".into(),
        name: "Frete grátis".into(),
        list: vec![
            project("w-1", "loja-api", first),
            project("w-2", "loja-web", second),
        ],
    }
}

fn prepared(path: &'static str, subject: &str) -> (&'static str, u16, String) {
    let body = serde_json::json!({
        "subject": subject, "body": null, "stagedFileCount": 1, "stagedFingerprint": "f",
    });
    (path, 200, body.to_string())
}

/// Lets the background reads and the delivery finish.
fn until(cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "never settled");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[gpui::test]
fn picking_a_project_shows_it_and_the_same_task_keeps_it(cx: &mut TestAppContext) {
    let (first, second) = (changed_checkout("a.txt"), changed_checkout("b.txt"));
    let (a, b) = (first.path(), second.path());
    let (column, cx, _setup) = open(cx, a, Some(a), vec![]);
    let task = two(a, b);
    column.update(cx, |column, cx| column.set_projects(Some(task), cx));
    cx.run_until_parked();
    // The files of both, not only of the one shown.
    column.read_with(cx, |column, _| {
        assert_eq!(column.change_count(), 2);
        assert_eq!(column.batch_offer(), Some(2));
        assert!(column.other_project().is_none());
    });
    let row = cx
        .debug_bounds("code-project-loja-web")
        .expect("a row each");
    cx.simulate_click(row.center(), Modifiers::none());
    cx.run_until_parked();
    let (root_a, root_b) = (
        a.to_string_lossy().into_owned(),
        b.to_string_lossy().into_owned(),
    );
    column.update(cx, |column, cx| {
        assert_eq!(column.root.as_deref(), Some(root_b.as_str()));
        assert_eq!(column.other_project().unwrap().id, "w-2");
        assert_eq!(column.agent_path(&root_a, "a.txt"), "a.txt");
        assert_eq!(
            column.agent_path(&root_b, "b.txt"),
            format!("{root_b}/b.txt")
        );
        // The task says again where it is: the picked project stays.
        column.set_root(Some(root_a.clone()), cx);
        assert_eq!(column.root.as_deref(), Some(root_b.as_str()));
        // Another task starts from its own checkout, with no list.
        column.set_root(None, cx);
        assert!(column.root.is_none() && column.project_list().is_empty());
    });
}

#[gpui::test]
fn every_project_is_delivered_and_one_that_stops_does_not_stop_the_next(cx: &mut TestAppContext) {
    let (first, second) = (changed_checkout("a.txt"), changed_checkout("b.txt"));
    let (a, b) = (first.path(), second.path());
    let (column, cx, setup) = open(
        cx,
        a,
        Some(a),
        vec![
            prepared(PREPARE, "feat: api"),
            prepared(OTHER_PREPARE, "feat: web"),
            (REQUEST, 500, r#"{"error":"protected branch"}"#.into()),
            (OTHER_REQUEST, 200, r#"{"ok":true}"#.into()),
        ],
    );
    let task = two(a, b);
    column.update(cx, |column, cx| column.set_projects(Some(task), cx));
    cx.run_until_parked();
    cx.update(|window, cx| column.update(cx, |column, cx| column.open_batch(window, cx)));
    until(cx, |cx| {
        cx.update(|_, cx| {
            let batch = column.read(cx).projects.batch.as_ref();
            batch.is_some_and(|batch| batch.ready(cx))
        })
    });
    column.update(cx, |column, cx| column.run_batch(cx));
    until(cx, |cx| {
        column.read_with(cx, |column, _| {
            let batch = column.projects.batch.as_ref();
            batch.is_some_and(|batch| batch.stage == Stage::Done)
        })
    });
    column.update(cx, |column, cx| {
        assert!(!column.delivery.busy);
        let batch = column.projects.batch.as_ref().unwrap();
        assert!(
            matches!(&batch.items[0].outcome, Outcome::Stopped(why) if why.contains("protected branch")),
            "{:?}",
            batch.items[0].outcome
        );
        // Still staged: trying again commits too.
        assert!(batch.items[0].left.commit && batch.items[0].left.request);
        assert_eq!(batch.items[1].outcome, Outcome::Delivered(None));
        column.see_batch_project(0, cx);
        assert!(column.projects.batch.is_none());
    });
    let calls = requests(setup);
    let sent = |path: &str| -> Value {
        let call = calls.iter().find(|(at, _)| at == path).unwrap();
        call.1.clone()
    };
    // The commit goes with the request, so the checks run once.
    let web = sent(OTHER_REQUEST);
    assert_eq!(web["title"], "feat: web");
    assert_eq!(web["commit"]["message"], "feat: web");
    assert_eq!(web["commit"]["stagedFingerprint"], "f");
    assert_eq!(web["commit"]["push"], true);
}
