//! The browser section of "Permitir Computer Use?": it shows for a chosen
//! Chromium browser only, with the address to paste while it is off.

use std::rc::Rc;

use gpui::{TestAppContext, VisualTestContext, WindowAppearance, px, size};

use super::approval::ComputerApprovals;
use crate::data::computer_use::{ComputerEvent, ControlRequest, DebuggingState};
use crate::data::desktop_api::DesktopApi;
use crate::test_support::fake_desktop_routes;
use crate::theme::{Theme, ThemePreference};

const WITH_DIA: &str = r#"{"supported":true,"runtimeAttached":true,"accessibility":{"granted":true,"canRequest":false},"screenRecording":{"granted":true,"canRequest":false},"targets":[{"bundleId":"com.apple.Notes","name":"Notas"},{"bundleId":"company.thebrowser.dia","name":"Dia"}],"browsers":[{"bundleId":"company.thebrowser.dia","browser":"Dia","setupUrl":"chrome://inspect/#remote-debugging","state":"off"}]}"#;

#[gpui::test]
fn a_chosen_browser_shows_how_to_turn_its_debugging_on(cx: &mut TestAppContext) {
    let (port, _server) =
        fake_desktop_routes(vec![("/api/v1/computer/bridge/status", 200, WITH_DIA.into())]);
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
    });
    let (approvals, cx) = cx.add_window_view(|_, cx| {
        let mut approvals = ComputerApprovals::new(None, Rc::new(|_, _| None), cx);
        approvals.set_api(DesktopApi::new(port, "k"));
        approvals
    });
    cx.simulate_resize(size(px(900.0), px(900.0)));
    cx.update(|_, cx| {
        approvals.update(cx, |approvals, cx| {
            approvals.apply(
                ComputerEvent::Requests(vec![ControlRequest {
                    request_id: "0123456789abcdef0123456789abcdef".into(),
                    session_id: "s-1".into(),
                    workspace_id: "w-1".into(),
                    provider_id: "codex".into(),
                    reason: "Ler o PR no Dia".into(),
                    remaining_ms: 120_000,
                    ..Default::default()
                }]),
                cx,
            )
        })
    });
    cx.run_until_parked();
    let status = cx.update(|_, cx| approvals.read(cx).status.clone()).expect("status");
    assert_eq!(status.browsers.len(), 1);
    assert_eq!(status.browsers[0].state, DebuggingState::Off);
    let refresh = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    };
    refresh(cx);
    // Nothing chosen: no browser section.
    assert!(cx.debug_bounds("computer-browser-0").is_none());
    // Notas is no browser.
    let notes = cx.debug_bounds("computer-app-0").expect("Notas");
    cx.simulate_click(notes.center(), gpui::Modifiers::none());
    refresh(cx);
    assert!(cx.debug_bounds("computer-browser-0").is_none());
    // Dia is.
    let dia = cx.debug_bounds("computer-app-1").expect("Dia");
    cx.simulate_click(dia.center(), gpui::Modifiers::none());
    refresh(cx);
    assert!(cx.debug_bounds("computer-browser-0").is_some());
    // On: the same section, now saying it is ready.
    cx.update(|_, cx| {
        approvals.update(cx, |approvals, _| {
            if let Some(status) = approvals.status.as_mut() {
                status.browsers[0].state = DebuggingState::On;
            }
        })
    });
    refresh(cx);
    assert!(cx.debug_bounds("computer-browser-0").is_some());
}
