//! A reply's HTML block on the stage, with a fake page for the engine: it
//! opens as the block held in memory, switches to its code and back, says
//! what it was refused from the internet until hidden or reloaded, and the
//! X takes it away.

use std::cell::RefCell;
use std::rc::Rc;

use futures::channel::mpsc::UnboundedSender;
use gpui::{
    Modifiers, ScrollDelta, ScrollWheelEvent, TestAppContext, VisualTestContext, point, px,
};

use super::html_view::PreviewPages;
use super::tests::open;
use crate::screens::browser::block_page::BLOCKED;
use crate::screens::browser::page::{FakePage, Page};
use crate::screens::browser::preview_page::PreviewSource;

const PAGE: &str = "<!doctype html><title>Resumo do pedido</title><h2>Total</h2>";

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector}"));
    cx.simulate_mouse_move(bounds.center(), None, Modifiers::none());
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

fn last_visibility(page: &FakePage) -> Option<String> {
    page.calls
        .borrow()
        .iter()
        .rev()
        .find(|call| call.starts_with("visible"))
        .cloned()
}

type Made = Rc<RefCell<Vec<(Rc<FakePage>, PreviewSource, UnboundedSender<String>)>>>;

fn fake_pages(cx: &mut VisualTestContext) -> Made {
    let made: Made = Rc::default();
    let pages = made.clone();
    cx.update(|_, cx| {
        cx.set_global(PreviewPages(Rc::new(move |_, source, outside, _| {
            let page = Rc::new(FakePage::default());
            pages
                .borrow_mut()
                .push((page.clone(), source.clone(), outside));
            Ok(page as Rc<dyn Page>)
        })))
    });
    made
}

#[gpui::test]
fn a_block_opens_as_its_own_page_and_switches_to_its_code(cx: &mut TestAppContext) {
    let (stage, cx, _repo, _) = open(cx);
    let made = fake_pages(cx);
    stage.update_in(cx, |stage, window, cx| {
        stage.open_html_block(PAGE.into(), window, cx)
    });
    cx.run_until_parked();
    let (page, source) = {
        let made = made.borrow();
        let (page, source, _) = made.first().expect("the page");
        (page.clone(), source.clone())
    };
    // The block itself, from memory: no folder of the project is served.
    assert!(matches!(source, PreviewSource::Block(html) if &*html == PAGE));
    assert_eq!(last_visibility(&page).as_deref(), Some("visible true"));
    assert!(cx.debug_bounds("stage-html-block-tab").is_some());
    assert!(cx.debug_bounds("stage-html-block-isolated").is_some());
    // "Código": the numbered source, the page out of the way; and back.
    click(cx, "stage-html-block-code");
    assert_eq!(last_visibility(&page).as_deref(), Some("visible false"));
    assert!(cx.debug_bounds("stage-html-block-code-view").is_some());
    click(cx, "stage-html-block-preview");
    assert_eq!(last_visibility(&page).as_deref(), Some("visible true"));
    // Behind the Chat it hides.
    stage.update(cx, |stage, cx| stage.show_chat(cx));
    cx.run_until_parked();
    assert_eq!(last_visibility(&page).as_deref(), Some("visible false"));
    // Its switch belongs to its own tab, not to the Chat.
    assert!(cx.debug_bounds("stage-html-block-code").is_none());
    assert!(cx.debug_bounds("stage-html-block-isolated").is_none());
    // The X takes it away.
    stage.update(cx, |stage, cx| stage.close(cx));
    cx.run_until_parked();
    stage.read_with(cx, |stage, _| {
        assert!(stage.html_block.is_none());
        assert!(!stage.has_content());
    });
}

#[gpui::test]
fn what_the_page_was_refused_is_said_until_hidden_or_reloaded(cx: &mut TestAppContext) {
    let (stage, cx, _repo, _) = open(cx);
    let made = fake_pages(cx);
    stage.update_in(cx, |stage, window, cx| {
        stage.open_html_block(PAGE.into(), window, cx)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("html-block-blocked").is_none());
    let (page, outside) = {
        let made = made.borrow();
        let (page, _, outside) = made.first().expect("the page");
        (page.clone(), outside.clone())
    };
    for uri in ["https://fonts.example/a.woff2", "https://cdn.example/x.png"] {
        outside.unbounded_send(format!("{BLOCKED}{uri}")).unwrap();
    }
    cx.run_until_parked();
    assert!(cx.debug_bounds("html-block-blocked").is_some());
    stage.read_with(cx, |stage, cx| {
        let view = stage.html_block.as_ref().unwrap().view.read(cx);
        assert_eq!(view.blocked, 2);
    });
    click(cx, "html-block-blocked-hide");
    assert!(cx.debug_bounds("html-block-blocked").is_none());
    // A reload starts the count again.
    outside
        .unbounded_send(format!("{BLOCKED}https://cdn.example/y.png"))
        .unwrap();
    cx.run_until_parked();
    assert!(cx.debug_bounds("html-block-blocked").is_none());
    click(cx, "stage-html-block-reload");
    assert!(page.calls.borrow().iter().any(|call| call == "reload"));
    stage.read_with(cx, |stage, cx| {
        let view = stage.html_block.as_ref().unwrap().view.read(cx);
        assert_eq!(view.blocked, 0);
    });
}

#[gpui::test]
fn a_diagram_takes_the_blocks_place(cx: &mut TestAppContext) {
    let (stage, cx, _repo, _) = open(cx);
    let _made = fake_pages(cx);
    stage.update_in(cx, |stage, window, cx| {
        stage.open_html_block(PAGE.into(), window, cx)
    });
    cx.run_until_parked();
    stage.update_in(cx, |stage, window, cx| {
        stage.open_diagram("flowchart LR\n  A --> B".into(), window, cx)
    });
    cx.run_until_parked();
    stage.read_with(cx, |stage, _| {
        assert!(stage.html_block.is_none());
        assert!(stage.diagram.is_some());
    });
    assert!(cx.debug_bounds("stage-html-block-tab").is_none());
}

#[gpui::test]
fn a_long_line_of_code_scrolls_sideways(cx: &mut TestAppContext) {
    let (stage, cx, _repo, _) = open(cx);
    let _made = fake_pages(cx);
    let long = format!("<p style=\"{}\">x</p>", "margin:0;".repeat(200));
    stage.update_in(cx, |stage, window, cx| {
        stage.open_html_block(format!("{PAGE}\n{long}"), window, cx)
    });
    cx.run_until_parked();
    click(cx, "stage-html-block-code");
    let view = cx
        .debug_bounds("stage-html-block-code-view")
        .expect("the code");
    let line = cx
        .debug_bounds("stage-html-block-code-view-line-2")
        .expect("the long line");
    // The row is as wide as its text, so the scroll knows how far it goes.
    assert!(line.size.width > view.size.width);
    let inside = view.center();
    cx.simulate_mouse_move(inside, None, Modifiers::none());
    cx.simulate_event(ScrollWheelEvent {
        position: inside,
        delta: ScrollDelta::Pixels(point(px(-200.0), px(0.0))),
        ..Default::default()
    });
    cx.run_until_parked();
    let moved = cx
        .debug_bounds("stage-html-block-code-view-line-2")
        .expect("the long line");
    assert!(moved.origin.x < line.origin.x, "{moved:?} vs {line:?}");
}
