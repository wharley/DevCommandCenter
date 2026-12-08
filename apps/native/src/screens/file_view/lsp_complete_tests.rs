//! Completing with a language server (a fake one in a thread): a `.` or
//! two letters open the menu, typing narrows it, ↓ Esc Enter Tab and
//! ⌃Space, and the import the server adds when an item is taken.

use std::sync::Arc;
use std::time::Duration;

use dcc_core::domain::indentation::DEFAULT_INDENTATION;
use dcc_infra::lsp::Language;
use gpui::{Entity, TestAppContext, VisualTestContext, WindowAppearance, px, size};

use super::FileView;
use crate::data::lsp::{Launcher, ServerState, install_hub};
use crate::theme::{Theme, ThemePreference};

fn wait(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) {
    for _ in 0..400 {
        cx.executor().advance_clock(Duration::from_millis(10));
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("never happened");
}

fn editor<'a>(
    text: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<FileView>, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    let launcher: Launcher = Arc::new(|_, _, on_event| {
        let (connection, _) = dcc_infra::lsp::fake::connect(on_event);
        Ok(Some((connection, "fake-ls".to_string())))
    });
    let hub = cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        super::bind_keys(cx);
        crate::ui::Toaster::init(cx);
        install_hub(launcher, Duration::from_secs(180), cx)
    });
    let text = text.to_string();
    let (view, cx) = cx.add_window_view(|_, cx| {
        FileView::new("src/a.ts".into(), text, DEFAULT_INDENTATION, false, cx)
            .with_lsp("/w".into(), cx)
    });
    cx.simulate_resize(size(px(900.0), px(500.0)));
    view.update_in(cx, |view, window, cx| {
        window.focus(&view.focus, cx);
        let end = view.buffer.text().len();
        view.buffer.go(end, false);
    });
    wait(cx, |cx| {
        hub.read_with(cx, |hub, _| {
            hub.state("/w", Language::TypeScript).map(|s| s.0)
        }) == Some(ServerState::Ready)
            && hub.read_with(cx, |hub, _| hub.diagnostics("/w", "src/a.ts").is_some())
    });
    (view, cx)
}

/// The labels the menu shows, and which is chosen.
fn menu(view: &Entity<FileView>, cx: &mut VisualTestContext) -> Option<(Vec<String>, usize)> {
    view.read_with(cx, |view, _| {
        let menu = view.lsp.as_ref()?.completing.menu.as_ref()?;
        let labels = menu
            .shown
            .iter()
            .map(|shown| menu.items[shown.index].label.clone())
            .collect();
        Some((labels, menu.selected))
    })
}

fn text(view: &Entity<FileView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |view, _| view.buffer.text().to_string())
}

#[gpui::test]
fn a_dot_opens_the_menu_typing_narrows_it_and_tab_brings_the_import(cx: &mut TestAppContext) {
    let (view, cx) = editor("const res = 1;\nres", cx);
    cx.simulate_input(".");
    wait(cx, |cx| menu(&view, cx).is_some());
    assert_eq!(
        menu(&view, cx).unwrap().0,
        [
            "canManage",
            "canManageGateways",
            "canRetry",
            "cancelSubscription"
        ]
    );
    assert!(cx.debug_bounds("lsp-complete").is_some());
    assert!(cx.debug_bounds("lsp-complete-hint").is_some());
    // The chosen item's signature, once the server says it.
    wait(cx, |cx| cx.debug_bounds("lsp-complete-signature").is_some());

    // "cS": the parts' first letters find it first.
    cx.simulate_input("c");
    cx.simulate_input("S");
    wait(cx, |cx| {
        menu(&view, cx).is_some_and(|(labels, _)| labels[0] == "cancelSubscription")
    });
    assert_eq!(
        menu(&view, cx).unwrap().0,
        ["cancelSubscription", "canManageGateways"]
    );

    // Tab takes it over the typed letters and its import comes in on top.
    cx.simulate_keystrokes("tab");
    wait(cx, |cx| text(&view, cx).starts_with("import"));
    assert_eq!(
        text(&view, cx),
        "import { cancelSubscription } from './api';\nconst res = 1;\nres.cancelSubscription"
    );
    let end = text(&view, cx).len();
    assert_eq!(view.read_with(cx, |view, _| view.buffer.cursor()), end);
    assert!(menu(&view, cx).is_none());
    assert!(cx.debug_bounds("lsp-complete").is_none());
    assert!(cx.debug_bounds("lsp-complete-hint").is_none());
}

#[gpui::test]
fn two_letters_open_it_escape_closes_and_ctrl_space_brings_it_back(cx: &mut TestAppContext) {
    let (view, cx) = editor("let a = 1;\n", cx);
    // One letter is not enough.
    cx.simulate_input("c");
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    assert!(menu(&view, cx).is_none());
    cx.simulate_input("a");
    wait(cx, |cx| menu(&view, cx).is_some());

    // ↓ chooses the next; Esc closes and leaves the text.
    cx.simulate_keystrokes("down");
    assert_eq!(menu(&view, cx).unwrap().1, 1);
    cx.simulate_keystrokes("escape");
    assert!(menu(&view, cx).is_none());
    assert_eq!(text(&view, cx), "let a = 1;\nca");

    // ⌃Space opens it by hand; Enter takes the first, no new line.
    cx.simulate_keystrokes("ctrl-space");
    wait(cx, |cx| menu(&view, cx).is_some());
    cx.simulate_keystrokes("enter");
    assert_eq!(text(&view, cx), "let a = 1;\ncanManage");

    // Moving off the name closes it; Enter then breaks the line.
    cx.simulate_input(".");
    wait(cx, |cx| menu(&view, cx).is_some());
    cx.simulate_keystrokes("left");
    assert!(menu(&view, cx).is_none());
    cx.simulate_keystrokes("right enter");
    assert_eq!(text(&view, cx), "let a = 1;\ncanManage.\n");
}
