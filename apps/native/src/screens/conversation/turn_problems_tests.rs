//! The turn's recap at the end of the reading: shown for its task, "Ver
//! Problemas" asks the shell, "Pedir para consertar" fills the composer
//! (never sends) and the card goes.

use std::rc::Rc;

use dcc_infra::lsp::{Diagnostic, Encoding, Language, Position, Range, Severity};
use gpui::TestAppContext;

use super::header_tests::{click, data, open, rows_with};
use crate::data::lsp::Problem;
use crate::data::lsp::turns::{TurnRecap, turn_checks};

fn recap() -> TurnRecap {
    let at = Position {
        line: 38,
        character: 4,
    };
    TurnRecap {
        root: "/w".into(),
        new: vec![Problem {
            path: "services/billing.ts".into(),
            language: Language::TypeScript,
            encoding: Encoding::Utf16,
            diagnostic: Diagnostic {
                range: Range { start: at, end: at },
                severity: Severity::Error,
                message: "Type 'string | boolean' is not assignable to type 'string'.".into(),
                code: Some("2322".into()),
                source: Some("ts".into()),
            },
        }],
        resolved: 1,
    }
}

#[gpui::test]
fn the_recap_shows_for_its_task_and_asks_the_agent_to_fix(cx: &mut TestAppContext) {
    let (view, cx, events, _server) = open(cx, Vec::new());
    view.update(cx, |view, cx| {
        let mut next = data();
        next.rows = rows_with(&["conserte o checkout"]);
        next.last_sequence = 2;
        view.apply(Rc::new(next), cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("turn-problems").is_none());
    let checks = cx.update(|_, cx| turn_checks(cx));
    checks.update(cx, |checks, cx| {
        checks.insert_for_tests("other", recap(), cx)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("turn-problems").is_none(), "another task's");

    checks.update(cx, |checks, cx| {
        checks.insert_for_tests("task", recap(), cx)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("turn-problems").is_some());

    click(cx, "turn-problems-show");
    assert_eq!(events.borrow().last(), Some(&"problems"));

    click(cx, "turn-problems-fix");
    let text = view.read_with(cx, |view, cx| {
        view.composer.read(cx).input.read(cx).text().to_string()
    });
    assert!(text.contains("services/billing.ts"), "{text}");
    assert!(text.contains("2322"), "{text}");
    assert!(cx.debug_bounds("turn-problems").is_none(), "the card goes");
}
