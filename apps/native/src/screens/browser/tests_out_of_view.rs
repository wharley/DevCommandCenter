//! An agent on the Browser of a task behind another one: a read or capture
//! runs on the hidden page; a click or key works it off screen, hands the
//! keyboard back to the window, and hides it again after the lease; on
//! screen nothing of that happens.

use std::rc::Rc;

use gpui::{TestAppContext, VisualTestContext};

use super::bridge::{Outgoing, SurfaceBridge};
use super::out_of_view::{LEASE, RESUME_WAIT};
use super::tests::{Pages, open};
use crate::data::browser_bridge::{BridgeOp, BridgeOpKind};

fn calls(pages: &Pages) -> Vec<String> {
    std::mem::take(&mut *pages.page.calls.borrow_mut())
}

#[gpui::test]
fn a_hidden_page_works_off_screen_and_hides_again(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("database.sqlite");
    let pages = Rc::new(Pages::default());
    let (surface, cx) = open(cx, &db, Some("https://example.com/docs"), &pages);
    let (bridge, outbox) = SurfaceBridge::for_test(41);
    cx.update(|_, cx| surface.update(cx, |surface, _| surface.bridge = Some(bridge)));
    *pages.page.answer.borrow_mut() = Some("0".into());
    let run = |cx: &mut VisualTestContext, kind: BridgeOpKind, op_id: u64| {
        cx.update(|_, cx| {
            surface.update(cx, |surface, cx| {
                surface.run_op(
                    BridgeOp {
                        op_id,
                        token: 41,
                        kind,
                    },
                    cx,
                )
            })
        });
        // A page out of hiding draws again before the operation runs.
        cx.executor().advance_clock(RESUME_WAIT);
        cx.run_until_parked();
    };
    let replies = |outbox: &std::sync::mpsc::Receiver<Outgoing>| -> Vec<u64> {
        outbox
            .try_iter()
            .filter_map(|message| match message {
                Outgoing::Reply(op_id, Ok(_)) => Some(op_id),
                _ => None,
            })
            .collect()
    };

    // On screen: the click is just a click.
    calls(&pages);
    run(cx, BridgeOpKind::Click { x: 0.5, y: 0.5 }, 1);
    assert_eq!(calls(&pages), ["click 0.5 0.5"]);

    // Its task goes behind another one.
    cx.update(|_, cx| {
        surface.update(cx, |surface, _| {
            surface.force_hidden = true;
            surface.show_page(false);
        })
    });
    // A capture runs on the hidden page: nothing comes out of hiding.
    calls(&pages);
    run(cx, BridgeOpKind::Snapshot, 10);
    assert!(!calls(&pages).contains(&"visible true".to_string()));
    assert!(!cx.update(|_, cx| surface.read(cx).is_out_of_view()));
    assert_eq!(replies(&outbox), [1, 10]);
    run(cx, BridgeOpKind::Click { x: 0.25, y: 0.5 }, 2);
    let after_click = calls(&pages);
    assert_eq!(
        after_click[..4],
        ["off screen", "visible true", "click 0.25 0.5", "blur"],
        "{after_click:?}"
    );
    assert!(cx.update(|_, cx| surface.read(cx).is_out_of_view()));
    // The page may take the keyboard again: it goes back a few more times.
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    assert_eq!(calls(&pages), ["blur", "blur", "blur"]);

    // A key is answered once WebKit has handled it, then the keyboard
    // goes back; already off screen, the page stays where it is.
    run(
        cx,
        BridgeOpKind::Press {
            key: "Enter".into(),
        },
        3,
    );
    let after_key = calls(&pages);
    assert_eq!(
        after_key[..3],
        ["press Enter", "evaluate", "blur"],
        "{after_key:?}"
    );
    assert_eq!(replies(&outbox), [2, 3]);

    // Still drawn a moment after the last operation, then hidden again.
    cx.executor().advance_clock(LEASE / 2);
    cx.run_until_parked();
    assert!(cx.update(|_, cx| surface.read(cx).is_out_of_view()));
    cx.executor().advance_clock(LEASE);
    cx.run_until_parked();
    assert!(calls(&pages).contains(&"visible false".to_string()));
    assert!(!cx.update(|_, cx| surface.read(cx).is_out_of_view()));

    // Back on screen in the middle of a lease, it stays shown.
    run(cx, BridgeOpKind::Click { x: 0.5, y: 0.5 }, 4);
    assert!(cx.update(|_, cx| surface.read(cx).is_out_of_view()));
    cx.update(|_, cx| {
        surface.update(cx, |surface, _| {
            surface.force_hidden = false;
            surface.show_page(true);
        })
    });
    calls(&pages);
    cx.executor().advance_clock(LEASE);
    cx.run_until_parked();
    assert!(!calls(&pages).contains(&"visible false".to_string()));
    assert!(!cx.update(|_, cx| surface.read(cx).is_out_of_view()));
}
