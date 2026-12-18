//! The editor with a language server (a fake one in a thread): the marks
//! on the lines, F8, the strip, the text following the typing, and the
//! file let go when the view goes.

use std::sync::Arc;
use std::time::Duration;

use dcc_core::domain::indentation::DEFAULT_INDENTATION;
use dcc_infra::lsp::Language;
use gpui::{Entity, TestAppContext, VisualTestContext, WindowAppearance, px, size};

use super::FileView;
use crate::data::lsp::{Launcher, LspHub, ServerState, install_hub};
use crate::theme::{Theme, ThemePreference};

fn wait(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) {
    for _ in 0..400 {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("never happened");
}

fn errors(hub: &Entity<LspHub>, cx: &mut VisualTestContext) -> Option<usize> {
    hub.read_with(cx, |hub, _| {
        hub.diagnostics("/w", "src/a.rs").map(|(d, _)| d.len())
    })
}

#[gpui::test]
fn the_servers_errors_mark_the_lines_and_follow_the_typing(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let launcher: Launcher = Arc::new(|_, _, on_event| {
        let (connection, _) = dcc_infra::lsp::fake::connect(on_event);
        Ok(Some((connection, "fake-ls".to_string())))
    });
    let hub = cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        super::bind_keys(cx);
        install_hub(launcher, Duration::from_secs(180), cx)
    });
    let (view, cx) = cx.add_window_view(|_, cx| {
        FileView::new(
            "src/a.rs".into(),
            "let x = 1;\nfine\nmore x\n".into(),
            DEFAULT_INDENTATION,
            false,
            cx,
        )
        .with_lsp("/w".into(), cx)
    });
    cx.simulate_resize(size(px(800.0), px(400.0)));
    view.update_in(cx, |view, window, cx| window.focus(&view.focus, cx));
    wait(cx, |cx| {
        errors(&hub, cx) == Some(2)
            && hub.read_with(cx, |hub, _| hub.state("/w", Language::Rust).map(|s| s.0))
                == Some(ServerState::Ready)
    });
    cx.run_until_parked();

    // Two lines marked, the caret's message at its end, two ticks, counts.
    view.read_with(cx, |view, _| {
        let marks = &view.lsp.as_ref().unwrap().marks;
        assert_eq!(marks.by_line.keys().copied().collect::<Vec<_>>(), [0, 2]);
        assert_eq!((marks.on_line(0)[0].start, marks.on_line(0)[0].end), (4, 5));
        assert_eq!(marks.counts(), (2, 0));
    });
    assert!(cx.debug_bounds("lsp-dot").is_some());
    assert!(cx.debug_bounds("lsp-inline").is_some());
    assert!(cx.debug_bounds("lsp-tick").is_some());
    assert!(cx.debug_bounds("lsp-counts").is_some());

    // F8 goes to the next one, round the file; ⇧F8 back.
    cx.simulate_keystrokes("f8");
    assert_eq!(view.read_with(cx, |view, _| view.buffer.cursor()), 4);
    cx.simulate_keystrokes("f8");
    let second = "let x = 1;\nfine\nmore ".len();
    assert_eq!(view.read_with(cx, |view, _| view.buffer.cursor()), second);
    cx.simulate_keystrokes("f8");
    assert_eq!(view.read_with(cx, |view, _| view.buffer.cursor()), 4);
    cx.simulate_keystrokes("shift-f8");
    assert_eq!(view.read_with(cx, |view, _| view.buffer.cursor()), second);

    // Fixed: the server gets the text after the pause and the marks go.
    view.update(cx, |view, cx| {
        view.replace_text("let y = 1;\nfine\nmore\n", cx)
    });
    cx.executor().advance_clock(Duration::from_millis(200));
    wait(cx, |cx| errors(&hub, cx) == Some(0));
    cx.run_until_parked();
    assert!(cx.debug_bounds("lsp-dot").is_none());
    assert!(cx.debug_bounds("lsp-tick").is_none());
    assert!(cx.debug_bounds("lsp-strip").is_some());

    // The view goes: the hub lets the file go.
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    // It still runs, waiting out the pause before it stops.
    assert_eq!(hub.read_with(cx, |hub, _| hub.running()), 1);
}

#[gpui::test]
fn a_missing_rust_server_shows_its_command_and_can_be_dismissed(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let hub = cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Dark, WindowAppearance::Dark));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        super::bind_keys(cx);
        install_hub(Arc::new(|_, _, _| Ok(None)), Duration::from_secs(180), cx)
    });
    let (_view, cx) = cx.add_window_view(|_, cx| {
        FileView::new(
            "lib.rs".into(),
            "fn main() {}\n".into(),
            DEFAULT_INDENTATION,
            true,
            cx,
        )
        .with_lsp("/w".into(), cx)
    });
    cx.simulate_resize(size(px(800.0), px(400.0)));
    wait(cx, |cx| {
        hub.read_with(cx, |hub, _| hub.state("/w", Language::Rust).map(|s| s.0))
            == Some(ServerState::Missing)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("lsp-copy-hint").is_some());
    let dismiss = cx.debug_bounds("lsp-dismiss").expect("Agora não");
    cx.simulate_click(dismiss.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("lsp-strip").is_none());
    assert!(hub.read_with(cx, |hub, _| hub.is_dismissed(Language::Rust)));
}

#[gpui::test]
fn activate_in_the_strip_installs_and_starts_typescript(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let installed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let ready = installed.clone();
    let launcher: Launcher = Arc::new(move |_, _, on_event| {
        if !ready.load(std::sync::atomic::Ordering::SeqCst) {
            return Ok(None);
        }
        let (connection, _) = dcc_infra::lsp::fake::connect(on_event);
        Ok(Some((connection, "vtsls".to_string())))
    });
    let done = installed.clone();
    let hub = cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        super::bind_keys(cx);
        let hub = install_hub(launcher, Duration::from_secs(180), cx);
        hub.update(cx, |hub, _| {
            hub.set_installer(Arc::new(move |_| {
                done.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok("0.2.9".into())
            }))
        });
        hub
    });
    let (_view, cx) = cx.add_window_view(|_, cx| {
        FileView::new(
            "a.ts".into(),
            "let x = 1;\n".into(),
            DEFAULT_INDENTATION,
            false,
            cx,
        )
        .with_lsp("/w".into(), cx)
    });
    cx.simulate_resize(size(px(900.0), px(400.0)));
    wait(cx, |cx| {
        hub.read_with(cx, |hub, _| {
            hub.state("/w", Language::TypeScript).map(|s| s.0)
        }) == Some(ServerState::Missing)
    });
    cx.run_until_parked();
    let activate = cx.debug_bounds("lsp-activate").expect("Ativar TypeScript");
    cx.simulate_click(activate.center(), gpui::Modifiers::none());
    // Ready, and its first word on the file arrived (the counts show it).
    wait(cx, |cx| {
        hub.read_with(cx, |hub, _| {
            hub.state("/w", Language::TypeScript).map(|s| s.0) == Some(ServerState::Ready)
                && hub.diagnostics("/w", "a.ts").is_some()
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("lsp-activate").is_none());
    assert!(cx.debug_bounds("lsp-counts").is_some());
}
