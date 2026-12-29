//! A window that floats over the other apps as its content only: a rounded
//! card with its own shadow on a see-through window, as tall as what it
//! holds. It opens on the screen with the pointer and grows from its top
//! edge, keeping its middle, so what the person reads never jumps.

use gpui::{App, Window};

/// How far down the screen the card's top is.
#[cfg(target_os = "macos")]
const DOWN: f64 = 0.2;

#[cfg(target_os = "macos")]
mod mac {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    /// This window's NSPanel, kept alive while something waits to move it.
    pub fn panel(window: &gpui::Window) -> Option<Retained<AnyObject>> {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
            return None;
        };
        let view = appkit.ns_view.as_ptr().cast::<AnyObject>();
        // SAFETY: `view` is GPUI's live NSView for this window.
        unsafe {
            let panel: *mut AnyObject = msg_send![view, window];
            Retained::retain(panel)
        }
    }

    /// The part of the pointer's screen the menu bar and the Dock leave.
    fn pointer_screen() -> Option<NSRect> {
        // SAFETY: NSScreen and NSEvent class reads on the main thread.
        unsafe {
            let at: NSPoint = msg_send![objc2::class!(NSEvent), mouseLocation];
            let screens: *mut AnyObject = msg_send![objc2::class!(NSScreen), screens];
            let count: usize = msg_send![screens, count];
            let mut first = None;
            for index in 0..count {
                let screen: *mut AnyObject = msg_send![screens, objectAtIndex: index];
                let frame: NSRect = msg_send![screen, frame];
                let visible: NSRect = msg_send![screen, visibleFrame];
                let inside = at.x >= frame.origin.x
                    && at.x < frame.origin.x + frame.size.width
                    && at.y >= frame.origin.y
                    && at.y < frame.origin.y + frame.size.height;
                if inside {
                    return Some(visible);
                }
                first.get_or_insert(visible);
            }
            first
        }
    }

    /// GPUI draws the card's shadow; the window has none of its own.
    pub fn prepare(panel: &AnyObject) {
        // SAFETY: a plain NSWindow setter on the main thread.
        unsafe {
            let _: () = msg_send![panel, setHasShadow: false];
        }
    }

    pub fn place(panel: &AnyObject, width: f64, height: f64, down: f64) {
        let Some(screen) = pointer_screen() else {
            return;
        };
        // Cocoa counts y up from the bottom.
        let top = screen.origin.y + screen.size.height * (1.0 - down);
        let x = screen.origin.x + (screen.size.width - width) / 2.0;
        set(panel, x, top, width, height);
    }

    pub fn fit(panel: &AnyObject, width: f64, height: f64) {
        // SAFETY: a plain NSWindow read on the main thread.
        let frame: NSRect = unsafe { msg_send![panel, frame] };
        if frame.size.width == width && frame.size.height == height {
            return;
        }
        let top = frame.origin.y + frame.size.height;
        let x = frame.origin.x + (frame.size.width - width) / 2.0;
        set(panel, x, top, width, height);
    }

    fn set(panel: &AnyObject, x: f64, top: f64, width: f64, height: f64) {
        let frame = NSRect::new(NSPoint::new(x, top - height), NSSize::new(width, height));
        // SAFETY: a plain NSWindow setter on the main thread.
        unsafe {
            let _: () = msg_send![panel, setFrame: frame, display: true];
        }
    }
}

/// Just opened: no shadow of the system's, near the top of the screen the
/// person is on.
pub fn open_at_pointer(window: &Window, width: f32, height: f32, cx: &App) {
    #[cfg(target_os = "macos")]
    if let Some(panel) = mac::panel(window) {
        mac::prepare(&panel);
        later(cx, move || {
            mac::place(&panel, width.into(), height.into(), DOWN)
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (window, width, height, cx);
}

/// As tall (and wide) as its content is now.
pub fn fit(window: &mut Window, width: f32, height: f32, cx: &App) {
    #[cfg(target_os = "macos")]
    {
        if let Some(panel) = mac::panel(window) {
            later(cx, move || mac::fit(&panel, width.into(), height.into()));
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = cx;
        window.resize(gpui::size(gpui::px(width), gpui::px(height)));
    }
}

/// Moving the window calls GPUI back at once: never from inside it.
#[cfg(target_os = "macos")]
fn later(cx: &App, work: impl FnOnce() + 'static) {
    cx.foreground_executor()
        .spawn(async move { work() })
        .detach();
}
