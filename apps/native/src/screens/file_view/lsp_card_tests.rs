//! The pointer over the text with a language server (a fake one in a
//! thread): a problem's card and "Consertar com o agente", a symbol's card
//! from the server, F12 and ⌘-clique asking for the definition, ⌃- back.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dcc_core::domain::indentation::DEFAULT_INDENTATION;
use dcc_infra::lsp::Language;
use gpui::{
    Entity, Modifiers, Point, TestAppContext, VisualTestContext, WindowAppearance, px, size,
};

use super::lsp_hover::CardBody;
use super::{FileView, FileViewEvent, LINE, LspEvent};
use crate::data::lsp::{Launcher, ServerState, install_hub};
use crate::theme::{Theme, ThemePreference};

const TEXT: &str = "let x = 1;\nfine value\n";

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

type Events = Rc<RefCell<Vec<FileViewEvent>>>;

fn editor(cx: &mut TestAppContext) -> (Entity<FileView>, &mut VisualTestContext, Events) {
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
    let (view, cx) = cx.add_window_view(|_, cx| {
        FileView::new(
            "src/a.ts".into(),
            TEXT.into(),
            DEFAULT_INDENTATION,
            false,
            cx,
        )
        .with_lsp("/w".into(), cx)
    });
    cx.simulate_resize(size(px(900.0), px(500.0)));
    view.update_in(cx, |view, window, cx| window.focus(&view.focus, cx));
    wait(cx, |cx| {
        hub.read_with(cx, |hub, _| {
            hub.state("/w", Language::TypeScript).map(|s| s.0)
        }) == Some(ServerState::Ready)
            && hub.read_with(cx, |hub, _| {
                hub.diagnostics("/w", "src/a.ts").map(|(d, _)| d.len())
            }) == Some(1)
    });
    cx.run_until_parked();
    let events: Events = Rc::default();
    let seen = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &FileViewEvent, _| {
            seen.borrow_mut().push(event.clone())
        })
        .detach()
    });
    (view, cx, events)
}

/// The middle of the character at `offset`, in the window.
fn over(view: &Entity<FileView>, offset: usize, cx: &mut VisualTestContext) -> Point<gpui::Pixels> {
    view.read_with(cx, |view, _| {
        let cell = view.geometry.get().cell;
        view.point_for(offset) + gpui::point(px(cell / 2.0), px(LINE / 2.0))
    })
}

fn card(view: &Entity<FileView>, cx: &mut VisualTestContext) -> Option<CardBody> {
    view.read_with(cx, |view, _| {
        view.lsp
            .as_ref()
            .and_then(|layer| layer.pointer.card.clone())
            .map(|card| card.body)
    })
}

#[gpui::test]
fn resting_on_a_problem_opens_its_card_and_the_agent_can_fix_it(cx: &mut TestAppContext) {
    let (view, cx, events) = editor(cx);
    let x = over(&view, 4, cx);
    cx.simulate_mouse_move(x, None, Modifiers::none());
    // Not at once: 300 ms of rest first.
    assert!(card(&view, cx).is_none());
    cx.executor().advance_clock(Duration::from_millis(350));
    cx.run_until_parked();
    assert!(matches!(card(&view, cx), Some(CardBody::Problem(_))));
    assert!(cx.debug_bounds("lsp-card").is_some());

    let fix = cx
        .debug_bounds("lsp-card-fix")
        .expect("Consertar com o agente");
    cx.simulate_click(fix.center(), Modifiers::none());
    cx.run_until_parked();
    let asked = events.borrow().iter().find_map(|event| match event {
        FileViewEvent::Lsp(LspEvent::AskAgent(prompt)) => Some(prompt.clone()),
        _ => None,
    });
    let asked = asked.expect("the agent's request");
    assert!(asked.starts_with("Conserte este problema em `src/a.ts` linha 1 (X1):"));
    assert!(asked.contains("> x is not allowed"));
    assert!(card(&view, cx).is_none());
}

#[gpui::test]
fn resting_on_a_symbol_shows_what_the_server_says_and_leaving_hides_it(cx: &mut TestAppContext) {
    let (view, cx, _) = editor(cx);
    let fine = over(&view, "let x = 1;\n".len() + 1, cx);
    cx.simulate_mouse_move(fine, None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_millis(350));
    wait(cx, |cx| {
        matches!(card(&view, cx), Some(CardBody::Symbol(_)))
    });
    assert!(cx.debug_bounds("lsp-card-signature").is_some());
    // Along the same word it stays.
    let same = over(&view, "let x = 1;\n".len() + 3, cx);
    cx.simulate_mouse_move(same, None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    assert!(card(&view, cx).is_some());
    // Past the text: gone 150 ms later.
    let away = gpui::point(px(850.0), px(400.0));
    cx.simulate_mouse_move(away, None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    assert!(card(&view, cx).is_none());
}

#[gpui::test]
fn f12_and_cmd_click_go_to_the_definition_and_ctrl_minus_comes_back(cx: &mut TestAppContext) {
    let (view, cx, events) = editor(cx);
    let at = "let x = 1;\n".len() + 1;
    view.update(cx, |view, cx| {
        view.buffer.go(at, false);
        cx.notify();
    });
    cx.simulate_keystrokes("f12");
    wait(cx, |_| !events.borrow().is_empty());
    let jump = events.borrow()[0].clone();
    let FileViewEvent::Lsp(LspEvent::Jump { from, to }) = jump else {
        panic!("a jump, got {jump:?}");
    };
    assert_eq!(
        (from.path.as_str(), from.line, from.column),
        ("src/a.ts", 1, 1)
    );
    assert_eq!((to.path.as_str(), to.line, to.column), ("src/a.ts", 0, 0));

    // ⌘ over a symbol makes it a link; ⌘-clique asks too.
    let fine = over(&view, at + 2, cx);
    cx.simulate_mouse_move(fine, None, Modifiers::command());
    cx.run_until_parked();
    let link = view.read_with(cx, |view, _| {
        view.lsp.as_ref().unwrap().pointer.link.clone()
    });
    assert_eq!(link, Some(at - 1..at + 3));
    cx.simulate_click(fine, Modifiers::command());
    wait(cx, |_| events.borrow().len() == 2);
    assert!(matches!(
        events.borrow()[1],
        FileViewEvent::Lsp(LspEvent::Jump { .. })
    ));

    cx.simulate_keystrokes("ctrl--");
    cx.run_until_parked();
    assert!(matches!(
        events.borrow().last(),
        Some(FileViewEvent::Lsp(LspEvent::Back(_)))
    ));
}
