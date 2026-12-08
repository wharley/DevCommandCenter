//! The agent on a Browser whose task is behind another one. Hidden, WebKit
//! pauses the page (no animation frames, timers once a second), and the
//! native click needs a view that is not hidden. While its agent acts, the
//! page leaves hiding for a place outside the window: drawn and running,
//! out of sight, out of reach of the person's clicks. [`LEASE`] after the
//! last operation it hides again.
//!
//! The keyboard stays the person's: the native click and key make the page
//! the window's first responder, and a page that focuses one of its fields
//! takes it again a moment later. Out of view, the window's own view gets
//! it back right after a click, and after a key once WebKit has handled it
//! (a key handed back earlier would reach the app).

use std::rc::Rc;
use std::time::Duration;

use gpui::{Bounds, Context, point, px, size};

use super::page::Page;
use super::surface::BrowserSurface;

/// Far left of any screen: drawn, never seen.
const AWAY: f32 = -20_000.0;
/// The size a page that never showed works at.
const DEFAULT_SIZE: (f32, f32) = (1280.0, 800.0);

/// How long a page stays out of view after its agent's last operation
/// (and the task's row says its agent is in the Browser).
pub const LEASE: Duration = Duration::from_secs(10);
/// The longest a key waits for WebKit to have handled it.
const KEY_HANDLED_WAIT: Duration = Duration::from_secs(2);
/// When the keyboard is handed back again, after an operation.
const FOCUS_GUARD: [Duration; 3] = [
    Duration::from_millis(50),
    Duration::from_millis(150),
    Duration::from_millis(400),
];

impl BrowserSurface {
    /// An agent's operation is coming: a page not on screen works out of
    /// view until [`LEASE`] after the last one.
    pub(super) fn agent_at_work(&mut self, cx: &mut Context<Self>) {
        if self.shown {
            return;
        }
        let Some(page) = self.page.clone() else {
            return;
        };
        if !self.out_of_view {
            self.out_of_view = true;
            // The size it had on screen, for the same layout the agent saw.
            let last = self.last_bounds.unwrap_or(Bounds {
                origin: point(px(0.), px(0.)),
                size: size(px(DEFAULT_SIZE.0), px(DEFAULT_SIZE.1)),
            });
            page.set_bounds(Bounds {
                origin: point(px(AWAY), last.origin.y),
                size: last.size,
            });
            page.set_visible(true);
        }
        self._out_of_view = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LEASE).await;
            let _ = this.update(cx, |surface, _| surface.end_out_of_view());
        }));
    }

    /// Back to hiding, unless it came on screen meanwhile.
    pub(super) fn end_out_of_view(&mut self) {
        self._out_of_view = None;
        if !std::mem::take(&mut self.out_of_view) || self.shown {
            return;
        }
        if let Some(page) = &self.page {
            page.set_visible(false);
        }
    }

    /// The page works out of view now.
    pub fn is_out_of_view(&self) -> bool {
        self.out_of_view
    }

    /// The keyboard back to the window, now and a few times after (the
    /// page may take it again), while the page stays off screen.
    pub(super) fn hand_keyboard_back(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.page.clone() else {
            return;
        };
        page.blur();
        cx.spawn(async move |this, cx| {
            let mut waited = Duration::ZERO;
            for at in FOCUS_GUARD {
                cx.background_executor().timer(at - waited).await;
                waited = at;
                let off_screen = this
                    .update(cx, |surface, _| !surface.shown)
                    .unwrap_or(false);
                if !off_screen {
                    return;
                }
                page.blur();
            }
        })
        .detach();
    }

    /// A key on an out-of-view page: answered, and the keyboard handed
    /// back, once WebKit has handled it (a script after it answers).
    pub(super) fn after_key_out_of_view(
        &mut self,
        page: Rc<dyn Page>,
        answer: impl FnOnce(&mut Self) + 'static,
        cx: &mut Context<Self>,
    ) {
        let (reply, handled) = futures::channel::oneshot::channel();
        page.evaluate("0", reply);
        cx.spawn(async move |this, cx| {
            // A page that never answers still gets its key answered.
            let waited = cx.background_executor().timer(KEY_HANDLED_WAIT);
            futures::future::select(handled, std::pin::pin!(waited)).await;
            let _ = this.update(cx, |surface, cx| {
                answer(surface);
                surface.hand_keyboard_back(cx);
            });
        })
        .detach();
    }
}
