//! The agent on a Browser whose task is behind another one. Hidden, WebKit
//! pauses the page (no animation frames, timers once a second), and the
//! native click needs a view that is not hidden. Hidden, the page still
//! runs scripts, loads and captures (WebKit paints the capture in software),
//! like the paused pages T3 and Orca drive by CDP; only a native click or key
//! takes it out of hiding, to a place outside the window: drawn and running,
//! out of sight, out of reach of the person's clicks. [`LEASE`] after the
//! last of those ends it hides again: drawn out of view, the page makes the
//! whole window draw again every frame (measured, F4). Coming out of hiding,
//! the click or key waits [`RESUME_WAIT`] for the page to draw first.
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

/// How long a page stays out of view after its agent's last operation ends.
pub(super) const LEASE: Duration = Duration::from_secs(2);
/// What an operation waits for a page that comes out of hiding to draw.
pub(super) const RESUME_WAIT: Duration = Duration::from_millis(100);
/// The longest a page stays out of view for operations that never end.
const OPERATION_CAP: Duration = Duration::from_secs(30);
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
    /// view until [`LEASE`] after the last one ends. True when it just came
    /// out of hiding (the operation waits [`RESUME_WAIT`]).
    pub(super) fn agent_at_work(&mut self, cx: &mut Context<Self>) -> bool {
        if self.shown {
            return false;
        }
        let Some(page) = self.page.clone() else {
            return false;
        };
        self.ops_in_flight += 1;
        // No hiding while it runs, short of an operation that never ends.
        self.hide_after(OPERATION_CAP, cx);
        if self.out_of_view {
            return false;
        }
        self.out_of_view = true;
        self.place_out_of_view();
        page.set_visible(true);
        true
    }

    pub(super) fn place_out_of_view(&mut self) {
        // The size it had on screen, for the same layout the agent saw.
        let last = self.last_bounds.unwrap_or(Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(DEFAULT_SIZE.0), px(DEFAULT_SIZE.1)),
        });
        self.place_page(Bounds {
            origin: point(px(AWAY), last.origin.y),
            size: last.size,
        });
    }

    /// An agent's operation ended: with none left, [`LEASE`] to hiding.
    pub(super) fn operation_done(&mut self, cx: &mut Context<Self>) {
        if !self.out_of_view {
            return;
        }
        self.ops_in_flight = self.ops_in_flight.saturating_sub(1);
        if self.ops_in_flight == 0 {
            self.hide_after(LEASE, cx);
        }
    }

    fn hide_after(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self._out_of_view = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |surface, _| surface.end_out_of_view());
        }));
    }

    /// Back to hiding, unless it came on screen meanwhile.
    pub(super) fn end_out_of_view(&mut self) {
        self._out_of_view = None;
        self.ops_in_flight = 0;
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
                surface.operation_done(cx);
            });
        })
        .detach();
    }
}
