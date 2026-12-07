//! A reply's diagram on the stage: drawn as an image, its code behind
//! "Código" with "Copiar código", a broken one straight to its code, and the
//! X takes it away.

use gpui::{Modifiers, TestAppContext, VisualTestContext};

use super::StageEvent;
use super::diagram::Picture;
use super::tests::open;

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector}"));
    cx.simulate_mouse_move(bounds.center(), None, Modifiers::none());
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

const FLOW: &str = "flowchart LR\n  A[Pedido] --> B[Agente]\n  B --> C[PR]";

#[gpui::test]
fn a_diagram_opens_drawn_and_switches_to_its_code(cx: &mut TestAppContext) {
    let (stage, cx, _repo, events) = open(cx);
    stage.update_in(cx, |stage, window, cx| {
        stage.open_diagram(FLOW.into(), window, cx)
    });
    cx.run_until_parked();
    stage.read_with(cx, |stage, _| {
        assert!(stage.has_content());
        let diagram = stage.diagram.as_ref().expect("on the stage");
        assert!(matches!(diagram.picture, Picture::Ready(_)));
    });
    assert!(cx.debug_bounds("stage-diagram-tab").is_some());
    assert!(cx.debug_bounds("image-view").is_some());
    click(cx, "mermaid-switch-code");
    assert!(cx.debug_bounds("stage-diagram-code").is_some());
    assert!(cx.debug_bounds("image-view").is_none());
    click(cx, "stage-diagram-copy");
    let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some(FLOW));
    click(cx, "mermaid-switch-diagram");
    assert!(cx.debug_bounds("image-view").is_some());
    stage.update(cx, |stage, cx| stage.close(cx));
    cx.run_until_parked();
    stage.read_with(cx, |stage, _| assert!(!stage.has_content()));
    assert!(matches!(
        events.borrow().last(),
        Some(StageEvent::Closed { to_changes: false })
    ));
}

#[gpui::test]
fn a_broken_diagram_shows_its_code_and_why(cx: &mut TestAppContext) {
    let (stage, cx, _repo, _) = open(cx);
    stage.update_in(cx, |stage, window, cx| {
        stage.open_diagram("flowchart LR\n  A -->".into(), window, cx)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("stage-diagram-code").is_some());
    assert!(cx.debug_bounds("mermaid-switch-code").is_none());
    assert!(cx.debug_bounds("stage-diagram-copy").is_some());
}

#[gpui::test]
fn a_file_takes_the_diagrams_place(cx: &mut TestAppContext) {
    let (stage, cx, repo, _) = open(cx);
    stage.update_in(cx, |stage, window, cx| {
        stage.open_diagram(FLOW.into(), window, cx)
    });
    cx.run_until_parked();
    let root = repo.path().to_string_lossy().into_owned();
    stage.update_in(cx, |stage, window, cx| {
        stage.open_file(root, "src/main.rs".into(), None, window, cx)
    });
    cx.run_until_parked();
    stage.read_with(cx, |stage, _| assert!(stage.diagram.is_none()));
    assert!(cx.debug_bounds("stage-diagram-tab").is_none());
}
