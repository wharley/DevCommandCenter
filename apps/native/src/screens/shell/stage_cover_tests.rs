//! A file on the stage covers the conversation, which stays mounted under
//! it: clicks on the editor must not reach the thread's text below (it would
//! start a selection there and take the keyboard from the editor).

use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext, point, px};

use super::tests::open_shell;
use crate::prefs::Prefs;
use crate::screens::code_column::CodeColumnEvent;
use crate::screens::stage::FileLoad;

#[gpui::test]
fn clicks_on_a_file_stay_on_the_stage_and_leave_the_thread_below_alone(cx: &mut TestAppContext) {
    let (shell, cx, _dir) = open_shell(cx, Prefs::default());
    let conversation = shell.read_with(cx, |shell, _| shell.conversation.clone());
    conversation.update(cx, |view, cx| {
        view.show_loaded(crate::screens::conversation::tests::history(false), cx)
    });
    cx.run_until_parked();
    let repo = crate::test_support::git_checkout(&[("a.rs", "fn a() {}\n".repeat(80).as_str())]);
    let root = repo.path().to_string_lossy().into_owned();
    let column = shell.read_with(cx, |shell, _| shell.code_column.clone());
    column.update(cx, |column, cx| column.set_root(Some(root.clone()), cx));
    shell.update(cx, |shell, _| shell.stage_root = Some(root));
    column.update(cx, |_, cx| {
        cx.emit(CodeColumnEvent::OpenFile("a.rs".into()))
    });
    cx.run_until_parked();
    let editor = shell.read_with(cx, |shell, cx| {
        match &shell
            .stage
            .read(cx)
            .files
            .as_ref()
            .expect("a.rs")
            .active()
            .unwrap()
            .load
        {
            Some(FileLoad::Text(view)) => view.clone(),
            _ => panic!("a.rs as text"),
        }
    });

    // Double clicks all over the editor, where the thread's text lies below.
    let stage = cx.debug_bounds("stage").expect("the stage");
    let (left, top) = (
        f32::from(stage.left()) as i32,
        f32::from(stage.top()) as i32,
    );
    let (right, bottom) = (
        f32::from(stage.right()) as i32,
        f32::from(stage.bottom()) as i32,
    );
    for y in (top + 80..(top + 400).min(bottom - 40)).step_by(40) {
        for x in (left + 60..right - 40).step_by(120) {
            let position = point(px(x as f32), px(y as f32));
            cx.simulate_event(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::none(),
                click_count: 2,
                first_mouse: false,
            });
            cx.simulate_event(MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::none(),
                click_count: 2,
            });
            cx.run_until_parked();
            let thread = conversation.read_with(cx, |view, _| view.has_selection());
            assert!(!thread, "the thread below took the click at {x},{y}");
            let focused =
                cx.update(|window, cx| editor.read(cx).focus.contains_focused(window, cx));
            assert!(focused, "the editor lost the keyboard at {x},{y}");
        }
    }
}
