//! The windows of the floating conversations (`screens::float_chat`), one a
//! task: asking for a task already floating brings its window forward. Each
//! opens where the quick composer was, or near the top of the screen the
//! person is on.

use std::collections::HashMap;

use gpui::{
    App, AppContext, Bounds, Global, Window, WindowBackgroundAppearance, WindowBounds,
    WindowHandle, WindowKind, WindowOptions, px, size,
};

use super::float_window::{self, Anchor};
use crate::data::foreground;
use crate::screens::float_chat::{FloatChat, FloatChatEvent, HEIGHT, Seed, WIDTH};

#[derive(Default)]
struct OpenChats(HashMap<String, WindowHandle<FloatChat>>);

impl Global for OpenChats {}

fn live(task: &str, cx: &App) -> Option<WindowHandle<FloatChat>> {
    let handle = *cx.try_global::<OpenChats>()?.0.get(task)?;
    cx.windows()
        .iter()
        .any(|window| window.window_id() == handle.window_id())
        .then_some(handle)
}

/// Opens the task's conversation at `anchor`, or brings it forward.
pub fn open(seed: Seed, anchor: Option<Anchor>, cx: &mut App) {
    let task = seed.task.clone();
    if let Some(handle) = live(&task, cx)
        && handle
            .update(cx, |chat, window, cx| {
                window.activate_window();
                chat.focus(window, cx);
            })
            .is_ok()
    {
        return;
    }
    // Another one floating there: this one steps down beside it.
    let open: Vec<String> = cx
        .try_global::<OpenChats>()
        .map(|chats| chats.0.keys().cloned().collect())
        .unwrap_or_default();
    let step = open.iter().filter(|task| live(task, cx).is_some()).count();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(WIDTH), px(HEIGHT)),
            cx,
        ))),
        titlebar: None,
        focus: true,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: true,
        is_resizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some("com.devcommandcenter.app".into()),
        ..Default::default()
    };
    let shown = task.clone();
    let opened = cx.open_window(options, |window, cx| {
        let chat = cx.new(|cx| FloatChat::new(seed, window, cx));
        float_window::open_at(window, anchor, WIDTH, HEIGHT, step, cx);
        cx.subscribe(&chat, move |_, event, cx| match event {
            FloatChatEvent::Close => close(&shown, cx),
            FloatChatEvent::OpenMain { changes } => go(shown.clone(), *changes, cx),
        })
        .detach();
        chat
    });
    match opened {
        Ok(handle) => {
            cx.default_global::<OpenChats>().0.insert(task, handle);
        }
        Err(error) => eprintln!("[dcc-native] could not float the conversation: {error:#}"),
    }
}

/// The window goes; the agent keeps working.
pub fn close(task: &str, cx: &mut App) {
    let Some(handle) = cx.default_global::<OpenChats>().0.remove(task) else {
        return;
    };
    // From inside its own events the window is busy: close it next.
    cx.defer(move |cx| {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    });
}

/// The main window takes the conversation over, draft included.
fn go(task: String, changes: bool, cx: &mut App) {
    let handle = live(&task, cx);
    cx.defer(move |cx| {
        let session =
            handle.and_then(|handle| handle.read_with(cx, |chat, cx| chat.shown_session(cx)).ok());
        close(&task, cx);
        if let Some(main) = super::menu_bar::show_main(cx) {
            let _ = main.update(cx, |shell, _, cx| {
                shell.open_from_float(task, session.flatten(), changes, cx)
            });
        }
    });
}

/// Something of a floating conversation that only the main window has (a
/// file, the terminal, the stage): it opens there, on that task. False for
/// any other window.
pub fn leave(window: &Window, cx: &mut App) -> bool {
    let Some(task) = foreground::floating_task(window, cx) else {
        return false;
    };
    go(task, false, cx);
    true
}
