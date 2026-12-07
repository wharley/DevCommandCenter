//! The panel: a new question goes to the desktop with its quote, comes back
//! as a tab, and its answer can be brought to the conversation.

use std::cell::RefCell;
use std::rc::Rc;

use dcc_core::domain::team_room_live::TurnNow;
use gpui::{TestAppContext, WindowAppearance, px, size};

use super::{SidePanel, SidePanelEvent};
use crate::data::desktop_api::DesktopApi;
use crate::data::side_questions::{Exchange, SideQuestion};
use crate::test_support::fake_desktop;
use crate::theme::{Theme, ThemePreference};

fn open(
    cx: &mut TestAppContext,
) -> (
    gpui::Entity<SidePanel>,
    &mut gpui::VisualTestContext,
    Rc<RefCell<Vec<SidePanelEvent>>>,
) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_area::bind_keys(cx);
        super::bind_keys(cx);
    });
    let (panel, cx) = cx.add_window_view(SidePanel::new);
    cx.simulate_resize(size(px(392.0), px(800.0)));
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    panel.update(cx, |_, cx| {
        cx.subscribe(&cx.entity(), move |_, _, event: &SidePanelEvent, _| {
            sink.borrow_mut().push(event.clone())
        })
        .detach();
    });
    (panel, cx, events)
}

fn answered(id: &str, question: &str, answer: &str) -> SideQuestion {
    SideQuestion {
        session_id: id.into(),
        title: question.into(),
        created_at: "2026-12-07T14:32:00.000Z".into(),
        exchanges: vec![Exchange {
            id: format!("{id}-1"),
            turn_id: Some("t1".into()),
            question: question.into(),
            answer: answer.into(),
        }],
        now: TurnNow::Idle,
    }
}

#[gpui::test]
fn a_question_about_a_reply_opens_a_tab(cx: &mut TestAppContext) {
    let (port, server) = fake_desktop(r#"{"sessionId":"side-1"}"#.into());
    let (panel, cx, _) = open(cx);
    panel.update_in(cx, |panel, window, cx| {
        panel.endpoint = Some(DesktopApi::new(port, "key"));
        panel.set_parent(Some("parent".into()), cx);
        panel.ask_about(Some("Arredonda no fim.".into()), None, window, cx);
        assert!(panel.open);
    });
    cx.simulate_input("por quê?");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let (request, body) = server.join().unwrap();
    assert!(
        request.starts_with("POST /api/v1/sessions/parent/side-questions"),
        "{request}"
    );
    let body: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["prompt"], "> Arredonda no fim.\n\npor quê?");
    panel.update(cx, |panel, cx| {
        assert_eq!(panel.selected.as_deref(), Some("side-1"));
        assert!(panel.quote.is_none());
        // Until its tab reads back, the question shows as on its way.
        assert!(panel.sending.is_some());
        panel.apply(
            vec![answered(
                "side-1",
                "> Arredonda no fim.\n\npor quê?",
                "Porque soma erros.",
            )],
            cx,
        );
        assert_eq!(panel.selected.as_deref(), Some("side-1"));
        assert!(panel.sending.is_none());
    });
}

#[gpui::test]
fn the_answer_is_brought_and_esc_keeps_the_tabs(cx: &mut TestAppContext) {
    let (panel, cx, events) = open(cx);
    panel.update_in(cx, |panel, window, cx| {
        panel.set_parent(Some("parent".into()), cx);
        panel.apply(
            vec![answered("side-1", "por quê?", "Porque soma erros.")],
            cx,
        );
        panel.select(Some("side-1".into()), window, cx);
        panel.toggle(window, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-enter");
    assert!(
        events
            .borrow()
            .contains(&SidePanelEvent::Bring("Porque soma erros.".into()))
    );
    cx.simulate_keystrokes("escape");
    panel.read_with(cx, |panel, _| {
        assert!(!panel.open);
        assert_eq!(panel.count(), 1);
    });
}

#[gpui::test]
fn ctrl_tab_walks_the_tabs_then_a_new_question(cx: &mut TestAppContext) {
    let (panel, cx, _) = open(cx);
    panel.update_in(cx, |panel, window, cx| {
        panel.set_parent(Some("parent".into()), cx);
        panel.apply(
            vec![answered("a", "um?", "1"), answered("b", "dois?", "2")],
            cx,
        );
        panel.toggle(window, cx);
    });
    cx.run_until_parked();
    let selected =
        |cx: &mut gpui::VisualTestContext| panel.read_with(cx, |panel, _| panel.selected.clone());
    assert_eq!(selected(cx), None);
    cx.simulate_keystrokes("ctrl-tab");
    assert_eq!(selected(cx).as_deref(), Some("a"));
    cx.simulate_keystrokes("ctrl-tab");
    assert_eq!(selected(cx).as_deref(), Some("b"));
    cx.simulate_keystrokes("ctrl-tab");
    assert_eq!(selected(cx), None);
}
