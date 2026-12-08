use std::time::Duration;

use dcc_infra::lsp::{Diagnostic, Encoding, Language, Position, Range};
use gpui::TestAppContext;

use super::super::{Launcher, ServerState, install_hub};
use super::*;

fn problem(path: &str, line: u32, severity: Severity, message: &str) -> Problem {
    let at = Position { line, character: 0 };
    Problem {
        path: path.into(),
        language: Language::TypeScript,
        encoding: Encoding::Utf16,
        diagnostic: Diagnostic {
            range: Range { start: at, end: at },
            severity,
            message: message.into(),
            code: Some("2322".into()),
            source: Some("ts".into()),
        },
    }
}

#[test]
fn only_errors_the_turn_added_count_and_moved_lines_do_not() {
    let before = [
        problem("a.ts", 3, Severity::Error, "Old."),
        problem("a.ts", 9, Severity::Error, "Gone."),
        problem("a.ts", 12, Severity::Warning, "Unused."),
    ];
    let after = [
        // Two lines down after an insert above: the same error.
        problem("a.ts", 5, Severity::Error, "Old."),
        problem("a.ts", 7, Severity::Error, "New."),
        problem("b.ts", 1, Severity::Error, "Old."),
        problem("a.ts", 20, Severity::Warning, "Another unused."),
    ];
    let (new, resolved) = compare(&before, &after);
    let messages: Vec<_> = new
        .iter()
        .map(|p| (p.path.as_str(), p.diagnostic.message.as_str()))
        .collect();
    assert_eq!(messages, [("a.ts", "New."), ("b.ts", "Old.")]);
    assert_eq!(resolved, 1);
}

#[test]
fn the_same_error_twice_counts_once_more() {
    let before = [problem("a.ts", 1, Severity::Error, "Same.")];
    let after = [
        problem("a.ts", 1, Severity::Error, "Same."),
        problem("a.ts", 4, Severity::Error, "Same."),
    ];
    let (new, resolved) = compare(&before, &after);
    assert_eq!(new.len(), 1);
    assert_eq!(new[0].diagnostic.range.start.line, 4);
    assert_eq!(resolved, 0);
}

fn fake_launcher() -> Launcher {
    std::sync::Arc::new(|_, _, on_event| {
        let (connection, _) = dcc_infra::lsp::fake::connect(on_event);
        Ok(Some((connection, "fake-ls".to_string())))
    })
}

fn wait(cx: &mut TestAppContext, done: impl Fn(&mut TestAppContext) -> bool) {
    for _ in 0..800 {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("never happened");
}

fn turn(open: bool, checkout: &str) -> Vec<TurnState> {
    vec![TurnState {
        task_id: "t1".into(),
        checkout: checkout.into(),
        open,
    }]
}

#[gpui::test]
fn a_turn_that_breaks_an_open_file_leaves_a_recap(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_string_lossy().to_string();
    std::fs::write(dir.path().join("a.rs"), "let a = 1;\n").unwrap();
    std::fs::write(dir.path().join("b.rs"), "let b = 1;\n").unwrap();
    let hub = cx.update(|cx| install_hub(fake_launcher(), Duration::from_secs(60), cx));
    let checks = cx.update(turn_checks);
    hub.update(cx, |hub, cx| {
        hub.open(&root, "a.rs", "let a = 1;\n", cx);
        hub.open(&root, "b.rs", "let b = 1;\n", cx);
    });
    wait(cx, |cx| {
        hub.read_with(cx, |hub, _| {
            hub.state(&root, Language::Rust).map(|s| s.0) == Some(ServerState::Ready)
        })
    });
    // b.rs has an edit not saved: the disk's text does not replace it.
    hub.update(cx, |hub, _| hub.change(&root, "b.rs", "let b = 2;\n"));

    checks.update(cx, |checks, cx| checks.observe(turn(true, &root), cx));
    std::fs::write(dir.path().join("a.rs"), "let x = 1;\n").unwrap();
    std::fs::write(dir.path().join("b.rs"), "let x = x;\n").unwrap();
    checks.update(cx, |checks, cx| checks.observe(turn(false, &root), cx));

    wait(cx, |cx| {
        checks.read_with(cx, |checks, _| checks.recap("t1").is_some())
    });
    let recap = checks.read_with(cx, |checks, _| checks.recap("t1").unwrap());
    assert_eq!(recap.root, root);
    assert_eq!(recap.new.len(), 1);
    assert_eq!(recap.new[0].path, "a.rs");
    assert_eq!(recap.resolved, 0);
    // The clean file follows the disk; the edited one keeps the edit.
    hub.read_with(cx, |hub, _| {
        assert_eq!(hub.disk_text(&root, "a.rs"), Some("let x = 1;\n"));
        assert_eq!(hub.disk_text(&root, "b.rs"), None);
        assert_eq!(hub.disk_reads(), 1);
    });

    // The next turn clears it.
    checks.update(cx, |checks, cx| checks.observe(turn(true, &root), cx));
    assert!(checks.read_with(cx, |checks, _| checks.recap("t1").is_none()));
}

#[gpui::test]
fn no_server_at_the_turn_start_means_no_recap(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let hub = cx.update(|cx| install_hub(fake_launcher(), Duration::from_secs(60), cx));
    let checks = cx.update(turn_checks);
    checks.update(cx, |checks, cx| checks.observe(turn(true, "/w"), cx));
    hub.update(cx, |hub, cx| hub.open("/w", "a.rs", "x\n", cx));
    checks.update(cx, |checks, cx| checks.observe(turn(false, "/w"), cx));
    cx.run_until_parked();
    assert!(checks.read_with(cx, |checks, _| checks.recap("t1").is_none()));
}
