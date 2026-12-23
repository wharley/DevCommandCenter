//! The strip and the notes of a machine's task on this Mac's simulator.

use std::cell::RefCell;
use std::rc::Rc;

use dcc_server::device_lend::project::{ExpoGo, Shown};
use gpui::{TestAppContext, px};

use super::floating::Presentation;
use super::lent::Lent;
use super::tests::{draw, first_picture, open};
use super::{DeviceEvent, Phase};
use crate::data::device::Simulator;

fn lent(connected: bool, answering: bool, expo_go: Option<ExpoGo>) -> Option<Lent> {
    Some(Lent {
        machine: "Servidor de homologação São Paulo 02 (reserva)".into(),
        connected,
        project: Some(Shown {
            port: 8081,
            expo: true,
            answering,
            expo_go,
        }),
    })
}

#[gpui::test]
fn a_machines_task_shows_where_the_app_runs_and_what_is_missing(cx: &mut TestAppContext) {
    let (panel, cx) = open(cx);
    let asked: Rc<RefCell<Vec<String>>> = Rc::default();
    let sink = asked.clone();
    cx.update(|_, cx| {
        cx.subscribe(&panel, move |_, event: &DeviceEvent, _| {
            if let DeviceEvent::AskAgent(text) = event {
                sink.borrow_mut().push(text.clone());
            }
        })
        .detach();
    });
    panel.update(cx, |panel, cx| {
        panel.current = Some(Simulator {
            udid: "LENT-TEST".into(),
            name: "iPhone 17 Pro".into(),
            runtime: "iOS 26.5".into(),
            booted: true,
            ipad: false,
            last_booted: None,
        });
        panel.phase = Phase::Live;
        panel.picture = Some(first_picture());
        panel.size = (1206, 2622);
        cx.notify();
    });
    draw(cx);
    assert!(cx.debug_bounds("device-lent").is_none(), "this Mac's task");

    // Working: the strip, 28 high and no wider than the panel; no note.
    panel.update(cx, |panel, cx| panel.set_lent(lent(true, true, None), cx));
    draw(cx);
    let strip = cx.debug_bounds("device-lent").expect("the strip");
    assert_eq!(strip.size.height, px(28.0));
    assert!(strip.size.width <= px(super::view::WIDTH));
    assert!(cx.debug_bounds("device-lent-note").is_none());

    // The server stopped there: the note asks the agent, in the draft.
    panel.update(cx, |panel, cx| panel.set_lent(lent(true, false, None), cx));
    draw(cx);
    let note = cx.debug_bounds("device-lent-note").expect("the note");
    let screen = cx.debug_bounds("device-screen").expect("the screen");
    assert!(note.left() >= screen.left() && note.right() <= screen.right());
    let ask = cx
        .debug_bounds("device-ask-agent")
        .expect("Pedir ao agente");
    cx.simulate_click(ask.center(), Default::default());
    cx.run_until_parked();
    assert_eq!(asked.borrow().len(), 1);
    assert!(asked.borrow()[0].contains("8081"));

    // The machine is away: the strip says it, with nothing to press.
    panel.update(cx, |panel, cx| panel.set_lent(lent(false, false, None), cx));
    draw(cx);
    assert!(cx.debug_bounds("device-lent-note").is_none());

    // Expo Go is missing: the panel comes out of the corner to ask.
    panel.update(cx, |panel, cx| {
        panel.set_presentation(Presentation::Floating, cx);
        panel.set_lent(lent(true, true, Some(ExpoGo::Missing)), cx);
        assert_eq!(panel.presentation, Presentation::Docked);
    });
    draw(cx);
    let note = cx.debug_bounds("device-lent-note").expect("the note");
    for id in ["device-expo-later", "device-expo-install"] {
        let button = cx.debug_bounds(id).expect(id);
        assert!(note.left() <= button.left() && button.right() <= note.right());
    }
    // It fails and says why, still offering it.
    let failed = Some(ExpoGo::Failed("Não deu para baixar o Expo Go".into()));
    panel.update(cx, |panel, cx| panel.set_lent(lent(true, true, failed), cx));
    draw(cx);
    assert!(cx.debug_bounds("device-expo-install").is_some());
}
