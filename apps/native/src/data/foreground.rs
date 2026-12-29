//! Whether the main window is in front. Background reads that shell out
//! (`git`, `gh`, `glab`) pause while it is not and run again as it comes
//! back, like the desktop's react-query (`refetchInterval` stops with the
//! window unfocused, `refetchOnWindowFocus` reads on return): each one
//! starts a process, which costs the Mac more than the read is worth while
//! nobody looks. Decorative loops (spinners, pulses, walking mascots, the
//! streaming reveal) hold still too: each frame lays the whole window out.

use std::collections::HashMap;

use gpui::{App, Global, Window, WindowId};

#[derive(Clone, Copy)]
pub struct Foreground(pub bool);

impl Global for Foreground {}

/// True until the window says otherwise (tests, the first frames).
pub fn is_foreground(cx: &App) -> bool {
    cx.try_global::<Foreground>()
        .is_none_or(|foreground| foreground.0)
}

/// The conversations floating over the other apps, by window: the person
/// follows those with the main window in the back.
#[derive(Default)]
struct Floating(HashMap<WindowId, String>);

impl Global for Floating {}

/// `window` floats a task's conversation from now on.
pub fn float(window: WindowId, task: String, cx: &mut App) {
    cx.default_global::<Floating>().0.insert(window, task);
}

pub fn unfloat(window: WindowId, cx: &mut App) {
    cx.default_global::<Floating>().0.remove(&window);
}

/// The task whose conversation `window` floats; none for the others.
pub fn floating_task(window: &Window, cx: &App) -> Option<String> {
    cx.try_global::<Floating>()?
        .0
        .get(&window.window_handle().window_id())
        .cloned()
}

/// Every task floating now.
pub fn floating_tasks(cx: &App) -> Vec<String> {
    cx.try_global::<Floating>()
        .map(|floating| floating.0.values().cloned().collect())
        .unwrap_or_default()
}

/// Whether someone may be looking at `window` move: the DCC is in front, or
/// the window floats over the app that is.
pub fn is_watched(window: &Window, cx: &App) -> bool {
    is_foreground(cx) || floating_task(window, cx).is_some()
}
