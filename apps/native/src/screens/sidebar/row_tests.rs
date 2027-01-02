//! What fits in a task's second line.

use dcc_core::domain::workspace_git::{WorkspaceGitStatusOutput, WorkspacePrStatusOutput};
use gpui::{TestAppContext, WindowAppearance};

use super::Sidebar;
use crate::data::git_watch::{DiffTotals, GitSnapshot};
use crate::data::loader::SidebarData;
use crate::data::tasks::{TaskMember, TaskSummary};
use crate::theme::{Theme, ThemePreference};

fn ready_to_merge() -> GitSnapshot {
    GitSnapshot {
        git: Some(WorkspaceGitStatusOutput {
            staged: vec![],
            unstaged: vec![],
            staged_fingerprint: String::new(),
            current_branch: Some("dcc/x".into()),
            ahead_of_remote_count: 0,
            behind_of_remote_count: 0,
            conflict_count: 0,
            merge_in_progress: false,
            has_remote: true,
        }),
        pr: Some(WorkspacePrStatusOutput {
            provider: Some("github".into()),
            host: None,
            number: Some(1409),
            title: None,
            url: Some("https://example.com/1409".into()),
            head_branch: Some("dcc/x".into()),
            base_branch: Some("main".into()),
            state: Some("OPEN".into()),
            is_draft: false,
            mergeable: Some("MERGEABLE".into()),
            merge_state_status: Some("CLEAN".into()),
            checks_failing: Some(false),
            merged_at: None,
        }),
        committed: Some(DiffTotals {
            files: 1,
            additions: 1,
            deletions: 0,
        }),
        git_at: Some(1),
        pr_at: Some(1),
        diff_at: Some(1),
        imported_branch: None,
    }
}

/// On a machine, with several projects, the state ends inside the line
/// (with "…") instead of being cut by its edge.
#[gpui::test]
fn the_state_of_a_machine_task_of_two_projects_fits_its_line(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
    });
    let root = |id: &str| format!("dcc-machine://m-row/home/dcc/{id}");
    let member = |id: &str| TaskMember {
        id: id.into(),
        project_name: format!("projeto-{id}"),
        branch: "main".into(),
        root_path: root(id),
        worktree_path: None,
    };
    let mut task = TaskSummary::test("w");
    task.root_path = root("site");
    task.members = vec![member("site"), member("api")];
    let data = SidebarData {
        tasks: vec![task],
        ..SidebarData::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let seen = dir.path().join("seen.json");
    let (sidebar, cx) = cx.add_window_view(|_, cx| Sidebar::new(false, false, false, seen, cx));
    sidebar.update(cx, |sidebar, cx| {
        sidebar.apply_for_tests(data, cx);
        sidebar.git_was_read("site".into(), ready_to_merge(), cx);
    });
    // As wide as the column is in the app.
    cx.simulate_resize(gpui::size(gpui::px(340.0), gpui::px(900.0)));
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();

    let line = cx.debug_bounds("task-row-detail").expect("the line");
    let state = cx.debug_bounds("task-row-projects").expect("the state");
    assert!(
        state.right() <= line.right(),
        "{state:?} ends past {line:?}"
    );
    assert!(
        state.size.width > gpui::px(60.0),
        "still readable: {state:?}"
    );
}
