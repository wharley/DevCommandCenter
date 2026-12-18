//! The editor's blame over a real checkout: the caret line's commit, the
//! gutter, the card stepping back in time and the agent's question.

use std::time::Duration;

use dcc_core::domain::indentation::DEFAULT_INDENTATION;
use gpui::{TestAppContext, WindowAppearance, px, size};

use super::{BlameEvent, FileView, FileViewEvent};
use crate::test_support::{git, git_checkout};
use crate::theme::{Theme, ThemePreference};

#[gpui::test]
fn the_line_shows_its_commit_and_the_card_goes_back_in_time(cx: &mut TestAppContext) {
    let repo = git_checkout(&[("a.txt", "one\ntwo\n")]);
    std::fs::write(repo.path().join("a.txt"), "one\nTWO\n").unwrap();
    git(repo.path(), &["commit", "-qam", "fix: two"]);
    let root = repo.path().to_string_lossy().into_owned();
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        super::bind_keys(cx);
    });
    let (view, cx) = cx.add_window_view(move |_, cx| {
        FileView::new(
            "a.txt".into(),
            "one\nTWO\n".into(),
            DEFAULT_INDENTATION,
            false,
            cx,
        )
        .with_blame(root, None, cx)
    });
    cx.simulate_resize(size(px(800.0), px(400.0)));
    view.update_in(cx, |view, window, cx| window.focus(&view.focus, cx));
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &FileViewEvent, _| {
            if let FileViewEvent::Blame(event) = event {
                seen.borrow_mut().push(event.clone())
            }
        })
        .detach()
    });
    cx.run_until_parked();
    let summary = |view: &FileView, line: usize| {
        let layer = view.blame.as_ref().unwrap();
        layer.at(line).map(|c| c.map(|c| c.summary.clone()))
    };
    view.read_with(cx, |view, _| {
        assert_eq!(summary(view, 0), Some(Some("first".into())));
        assert_eq!(summary(view, 1), Some(Some("fix: two".into())));
    });

    // ⌘⌥B: the gutter, drawn with the age bar.
    cx.simulate_keystrokes("cmd-alt-b");
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.blame.as_ref().unwrap().gutter));

    // The card on line 2, then a click on "Blame antes deste commit".
    view.update(cx, |view, cx| view.open_blame_card(Some(1), cx));
    cx.run_until_parked();
    let before = cx
        .debug_bounds("blame-card-before")
        .expect("the card's button");
    cx.simulate_click(before.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        let card = view.blame.as_ref().unwrap().card.as_ref().unwrap();
        let subjects: Vec<_> = card
            .steps
            .iter()
            .map(|step| step.commit.as_ref().unwrap().summary.clone())
            .collect();
        assert_eq!(subjects, ["fix: two", "first"]);
        assert!(!card.loading);
    });
    view.update(cx, |view, cx| view.blame_forward(cx));

    // ⌘⌥A: the line and the commit the card shows go to the agent.
    cx.simulate_keystrokes("cmd-alt-a");
    cx.run_until_parked();
    let asked = events.borrow().iter().find_map(|event| match event {
        BlameEvent::AskAgent(prompt) => Some(prompt.clone()),
        _ => None,
    });
    let asked = asked.expect("the agent is asked");
    assert!(asked.contains("linha 2") && asked.contains("fix: two") && asked.contains("TWO"));

    // Typing hides it; once it stops, the edited line is not committed.
    cx.simulate_keystrokes("x");
    view.read_with(cx, |view, _| {
        let layer = view.blame.as_ref().unwrap();
        assert!(layer.typing);
        assert!(layer.card.is_none(), "an edit closes the card");
    });
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert!(!view.blame.as_ref().unwrap().typing);
        let line = view.buffer.line_of(view.buffer.cursor());
        assert_eq!(summary(view, line), Some(None), "the typed line is new");
    });

    // ⌘⌥H: this file in "Histórico".
    cx.simulate_keystrokes("cmd-alt-h");
    assert!(
        events
            .borrow()
            .contains(&BlameEvent::FileHistory("a.txt".into()))
    );
}
