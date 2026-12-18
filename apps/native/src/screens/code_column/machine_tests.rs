//! The column of a task that runs on a machine: the same files, changes and
//! delivery as a local task, read and changed on that machine.

use gpui::{TestAppContext, WindowAppearance, px, size};

use super::{CodeColumn, CodeColumnTab, Loaded};
use crate::data::desktop_api::{DesktopApi, GitAction};
use crate::i18n::Translate;
use crate::test_support::fake_desktop_routes;
use crate::theme::{Theme, ThemePreference};

const FILES: &str = "/api/v1/machines/m-1/proxy/api/v1/git/checkout/files";
const STATUS: &str = "/api/v1/machines/m-1/proxy/api/v1/git/checkout/status";
const BRANCH: &str = "/api/v1/machines/m-1/proxy/api/v1/git/checkout/branch-diff";
const DELIVERY: &str = "/api/v1/machines/m-1/proxy/api/v1/git/checkout/delivery";
const STAGE: &str = "/api/v1/machines/m-1/proxy/api/v1/git/stage-file";

fn status(staged: bool) -> String {
    let entry = r#"[{"path":"src/pay.ts","absolutePath":"/srv/app/src/pay.ts","name":"pay.ts","status":"M","insertions":4,"deletions":1}]"#;
    let (staged, unstaged) = if staged { (entry, "[]") } else { ("[]", entry) };
    format!(
        r#"{{"staged":{staged},"unstaged":{unstaged},"stagedFingerprint":"f","currentBranch":"dcc/pay",
        "aheadOfRemoteCount":0,"behindOfRemoteCount":0,"conflictCount":0,"mergeInProgress":false,"hasRemote":true}}"#
    )
}

#[gpui::test]
fn a_machines_task_has_the_local_ones_files_changes_and_delivery(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
    });
    let (port, machine) = fake_desktop_routes(vec![
        (
            FILES,
            200,
            r#"{"tracked":["Cargo.toml","src/pay.ts"],"ignored":[".env"]}"#.into(),
        ),
        (STATUS, 200, status(false)),
        (BRANCH, 200, r#"{"changes":[],"baseBranch":"main"}"#.into()),
        (
            DELIVERY,
            200,
            r#"{"task":{"id":"w-1","projectId":"p-1","name":"Pay","rootPath":"/srv/app","baseBranch":"main",
                "worktreePath":null,"source":null,"state":"ready","setupReport":null,"pinnedAt":null,
                "createdAt":"2026-12-18T00:00:00Z","updatedAt":"2026-12-18T00:00:00Z"},
                "pullRequest":null,"policy":null}"#
                .into(),
        ),
        (STAGE, 200, r#"{"ok":true}"#.into()),
        (STATUS, 200, status(true)),
    ]);
    let (column, cx) = cx.add_window_view(|_, cx| CodeColumn::new(CodeColumnTab::Files, cx));
    cx.simulate_resize(size(px(380.0), px(700.0)));
    column.update(cx, |column, cx| {
        column.endpoint = Some(DesktopApi::new(port, "k"));
        column.set_root(Some("dcc-machine://m-1/srv/app".into()), cx);
        // Not answered yet: "nothing to deliver" would be a guess.
        let details = column.delivery_details(cx).expect("the card's delivery");
        assert_eq!(details.standing_text, cx.t("commit.rail.status.reading"),);
    });
    cx.run_until_parked();
    column.read_with(cx, |column, cx| {
        let Loaded::Ready(files) = &column.files else {
            panic!("the machine's files: {:?}", column.files);
        };
        assert_eq!(files.paths, ["Cargo.toml", "src/pay.ts", ".env"]);
        assert!(files.ignored.contains(".env"));
        assert_eq!(column.change_count(), 1);
        let task = column
            .delivery
            .task
            .as_ref()
            .expect("the task, from the machine");
        assert_eq!(task.id.0, "w-1");
        // The header's buttons and the details card, as a local task's.
        let dock = column.dock().expect("the delivery's buttons");
        assert!(!dock.loading && !dock.actions.is_empty());
        let details = column.delivery_details(cx).expect("the card's delivery");
        assert_eq!(details.branch.as_deref(), Some("dcc/pay"));
    });
    // Staging runs there, with the folder as the machine names it.
    column.update(cx, |column, cx| {
        column.git_file(GitAction::Stage, "src/pay.ts", cx)
    });
    cx.run_until_parked();
    let asked = machine.join().unwrap();
    cx.run_until_parked();
    column.read_with(cx, |column, _| {
        let status = column.status.as_ref().unwrap();
        assert_eq!((status.staged.len(), status.unstaged.len()), (1, 0));
    });
    let (_, sent) = asked
        .iter()
        .find(|(request, _)| request.ends_with("stage-file"))
        .expect("staged on the machine");
    let sent: serde_json::Value = serde_json::from_str(sent).unwrap();
    assert_eq!(sent["workspaceRoot"], "/srv/app");
}
