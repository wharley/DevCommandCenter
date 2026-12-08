//! The commit on the stage, driven headlessly over a real checkout and a
//! fake desktop for the actions.

use dcc_core::domain::git_history::{CommitAction, CommitActionOutcome};
use gpui::{TestAppContext, WindowAppearance};

use super::actions::{agent_prompt, conflict_prompt};
use super::{CommitView, CommitViewEvent, Load, Strip};
use crate::data::desktop_api::DesktopApi;
use crate::test_support::{desktop_done, fake_desktop_routes, git, git_checkout};
use crate::theme::{Theme, ThemePreference};

fn open(
    root: String,
    sha: String,
    cx: &mut TestAppContext,
) -> (gpui::Entity<CommitView>, &mut gpui::VisualTestContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        super::bind_keys(cx);
    });
    cx.add_window_view(move |_, cx| CommitView::new(root, sha, cx))
}

fn head(dir: &std::path::Path) -> String {
    let out = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[gpui::test]
fn the_commit_reads_its_files_and_steps_through_them(cx: &mut TestAppContext) {
    let repo = git_checkout(&[("a.txt", "one\n")]);
    std::fs::write(repo.path().join("a.txt"), "two\n").unwrap();
    std::fs::write(repo.path().join("b.txt"), "b\n").unwrap();
    git(repo.path(), &["add", "-A"]);
    git(
        repo.path(),
        &["commit", "-q", "-m", "fix: two", "-m", "Why it changed."],
    );
    let sha = head(repo.path());
    let root = repo.path().to_string_lossy().into_owned();
    let (view, cx) = open(root, sha[..7].to_string(), cx);
    cx.run_until_parked();
    view.update(cx, |view, cx| {
        let Load::Ready(detail) = &view.detail else {
            panic!("the commit is read");
        };
        assert_eq!(detail.commit.subject, "fix: two");
        assert_eq!(detail.body.trim(), "Why it changed.");
        assert_eq!(detail.files.len(), 2);
        assert_eq!(view.sha, sha, "the short name becomes the full one");
        assert!(matches!(view.diff, Some(super::FileDiff::Ready(_))));
        view.step_file(1, cx);
        assert_eq!(view.file, 1);
        view.step_file(1, cx);
        assert_eq!(view.file, 1, "J stops at the last file");
        view.open_parent(cx);
    });
    cx.run_until_parked();
    view.update(cx, |view, _| {
        assert_eq!(view.detail().unwrap().commit.subject, "first");
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("commit-view").is_some());
}

#[gpui::test]
fn a_long_message_scrolls_inside_its_box(cx: &mut TestAppContext) {
    let repo = git_checkout(&[("a.txt", "one\n")]);
    std::fs::write(repo.path().join("a.txt"), "two\n").unwrap();
    let body: String = (1..=40).map(|n| format!("- item {n}\n")).collect();
    git(repo.path(), &["commit", "-qam", "feat: long", "-m", &body]);
    let sha = head(repo.path());
    let root = repo.path().to_string_lossy().into_owned();
    let (view, cx) = open(root, sha, cx);
    cx.simulate_resize(gpui::size(gpui::px(900.0), gpui::px(700.0)));
    cx.run_until_parked();
    let bounds = cx.debug_bounds("commit-body").expect("the message box");
    assert!(f32::from(bounds.size.height) <= 160.5, "kept short");
    cx.simulate_event(gpui::ScrollWheelEvent {
        position: bounds.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.0), gpui::px(-120.0))),
        ..Default::default()
    });
    cx.run_until_parked();
    let offset = view.read_with(cx, |view, _| view.body_scroll.offset().y);
    assert!(
        f32::from(offset) < 0.0,
        "the rest of the message is reachable"
    );
}

#[gpui::test]
fn revert_asks_first_then_says_what_happened(cx: &mut TestAppContext) {
    let repo = git_checkout(&[("a.txt", "one\n")]);
    std::fs::write(repo.path().join("a.txt"), "two\n").unwrap();
    git(repo.path(), &["commit", "-qam", "fix: two"]);
    let sha = head(repo.path());
    let root = repo.path().to_string_lossy().into_owned();
    let created = "c".repeat(40);
    let (port, desktop) = fake_desktop_routes(vec![(
        "/api/v1/git/history/action",
        200,
        format!(r#"{{"outcome":"landed","sha":"{created}"}}"#),
    )]);
    let (view, cx) = open(root.clone(), sha.clone(), cx);
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &CommitViewEvent, _| {
            seen.borrow_mut().push(event.clone())
        })
        .detach()
    });
    cx.run_until_parked();
    view.update(cx, |view, cx| {
        view.endpoint = Some(DesktopApi::new(port, "k"));
        view.ask(CommitAction::Revert, cx);
        assert!(matches!(
            view.strip,
            Some(Strip::Confirm(CommitAction::Revert))
        ));
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("commit-strip-revert").is_some());
    view.update_in(cx, |view, window, cx| window.focus(&view.focus, cx));
    cx.simulate_keystrokes("cmd-enter");
    assert!(desktop_done(&desktop, || cx.run_until_parked()));
    let requests = desktop.join().unwrap();
    assert!(requests[0].1.contains(r#""action":"revert""#));
    assert!(requests[0].1.contains(&sha));
    view.update(cx, |view, _| {
        assert!(matches!(
            &view.strip,
            Some(Strip::Outcome(CommitAction::Revert, CommitActionOutcome::Landed { sha }))
                if *sha == created
        ));
    });
    assert!(events.borrow().contains(&CommitViewEvent::HistoryChanged));
    // Esc closes the strip, then goes back to the Chat.
    cx.simulate_keystrokes("escape");
    view.update(cx, |view, _| assert!(view.strip.is_none()));
    cx.simulate_keystrokes("escape");
    assert_eq!(events.borrow().last(), Some(&CommitViewEvent::Back));
}

#[test]
fn the_agent_is_told_the_commit_and_how_to_finish_a_conflict() {
    let sha = "3f2a91c0000000000000000000000000000000ab";
    assert_eq!(
        agent_prompt(sha, "fix: x", false),
        "Veja o commit 3f2a91c (\"fix: x\") no histórico desta tarefa: "
    );
    let prompt = conflict_prompt(
        CommitAction::CherryPick,
        sha,
        &["a.ts".into(), "b.ts".into()],
        false,
    );
    assert!(prompt.contains("a.ts, b.ts"));
    assert!(prompt.contains("git cherry-pick --continue --no-edit"));
}
