//! Each task keeps its Browser: switching tasks hides the page instead of
//! closing it, and coming back shows it where it was (same page, same
//! login, same scroll). At most [`MAX_ALIVE`] pages live at once, the one
//! on screen included; past that, and after [`IDLE`] hidden, the oldest
//! hidden page closes, and opening that task's Browser again starts on its
//! last URL (kept per task for 30 days).

use std::time::{Duration, Instant};

use gpui::{Context, Entity};

use super::Shell;
use super::browser::OpenBrowser;
use crate::screens::browser::BrowserSurface;

/// Pages alive at once, the one on screen included.
pub(super) const MAX_ALIVE: usize = 4;
/// A hidden page closes after this long.
pub(super) const IDLE: Duration = Duration::from_secs(30 * 60);
/// How often hidden pages are checked for [`IDLE`].
const IDLE_CHECK: Duration = Duration::from_secs(60);

/// The tasks' hidden Browsers, oldest first.
#[derive(Default)]
pub(super) struct KeptBrowsers {
    pages: Vec<Kept>,
}

struct Kept {
    task_id: String,
    open: OpenBrowser,
    hidden_at: Instant,
}

impl KeptBrowsers {
    /// Keeps a task's Browser, hidden from `now`.
    fn keep(&mut self, task_id: String, open: OpenBrowser, now: Instant) {
        self.pages.retain(|kept| kept.task_id != task_id);
        self.pages.push(Kept {
            task_id,
            open,
            hidden_at: now,
        });
    }

    /// The task's hidden Browser, taken out to show.
    fn take(&mut self, task_id: &str) -> Option<OpenBrowser> {
        let index = self.pages.iter().position(|kept| kept.task_id == task_id)?;
        Some(self.pages.remove(index).open)
    }

    /// The hidden Browsers past the limit, oldest first, taken out to close.
    fn over_limit(&mut self, shown: bool) -> Vec<OpenBrowser> {
        let room = MAX_ALIVE.saturating_sub(usize::from(shown));
        let extra = self.pages.len().saturating_sub(room);
        self.pages.drain(..extra).map(|kept| kept.open).collect()
    }

    /// The hidden Browsers hidden for [`IDLE`] by `now`, taken out to close.
    fn idle(&mut self, now: Instant) -> Vec<OpenBrowser> {
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pages)
            .into_iter()
            .partition(|kept| now.saturating_duration_since(kept.hidden_at) >= IDLE);
        self.pages = kept;
        gone.into_iter().map(|kept| kept.open).collect()
    }

    /// A hidden Browser closed itself (its page went away).
    fn forget(&mut self, surface: &Entity<BrowserSurface>) -> bool {
        let before = self.pages.len();
        self.pages.retain(|kept| kept.open.surface != *surface);
        before != self.pages.len()
    }

    pub(super) fn find(&mut self, surface: &Entity<BrowserSurface>) -> Option<&mut OpenBrowser> {
        self.pages
            .iter_mut()
            .find(|kept| kept.open.surface == *surface)
            .map(|kept| &mut kept.open)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn tasks(&self) -> Vec<String> {
        self.pages.iter().map(|kept| kept.task_id.clone()).collect()
    }
}

/// Closes Browsers taken out of the shell: their pages go, and the desktop
/// forgets their lifecycles.
fn close_all(gone: Vec<OpenBrowser>, cx: &mut Context<Shell>) {
    for open in gone {
        open.surface.update(cx, |surface, cx| surface.close(cx));
    }
}

impl Shell {
    /// Another task: the Browser on screen is kept hidden, and the task's
    /// own kept Browser, if any, comes back.
    pub(super) fn browser_task_changed(&mut self, task_id: Option<&str>, cx: &mut Context<Self>) {
        let open_for = self
            .browser
            .open
            .as_ref()
            .map(|open| open.surface.read(cx).request.workspace_id.clone());
        if open_for.as_deref() == task_id {
            return;
        }
        let now = cx.background_executor().now();
        if let Some(open) = self.browser.open.take() {
            open.surface.update(cx, |surface, _| surface.show_page(false));
            if let Some(task) = open_for {
                self.browser.kept.keep(task, open, now);
            }
        }
        if let Some(task) = task_id {
            self.browser.open = self.browser.kept.take(task);
            if self.browser.open.is_some() {
                self.browser.width = self.browser.widths.get(task);
                self.terminal.update(cx, |dock, cx| dock.hide(cx));
            }
        }
        self.trim_kept_browsers(cx);
        self.sync_header(cx);
        cx.notify();
    }

    /// A task's new Browser that was never on screen, in the place of the
    /// one it had.
    pub(super) fn keep_browser_behind(
        &mut self,
        task_id: String,
        open: OpenBrowser,
        cx: &mut Context<Self>,
    ) {
        let before = self.browser.kept.take(&task_id);
        close_all(before.into_iter().collect(), cx);
        let now = cx.background_executor().now();
        self.browser.kept.keep(task_id, open, now);
        self.trim_kept_browsers(cx);
    }

    /// No more than [`MAX_ALIVE`] pages: the oldest hidden ones close.
    pub(super) fn trim_kept_browsers(&mut self, cx: &mut Context<Self>) {
        let gone = self.browser.kept.over_limit(self.browser.open.is_some());
        close_all(gone, cx);
    }

    /// A Browser closed itself: the one on screen, or a hidden one.
    pub(super) fn browser_surface_closed(
        &mut self,
        surface: &Entity<BrowserSurface>,
        cx: &mut Context<Self>,
    ) {
        let shown = self
            .browser
            .open
            .as_ref()
            .is_some_and(|open| open.surface == *surface);
        if shown {
            self.close_browser(cx);
        } else {
            self.browser.kept.forget(surface);
        }
    }

    /// The tasks with a hidden Browser kept alive.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn kept_browser_tasks(&self) -> Vec<String> {
        self.browser.kept.tasks()
    }

    /// Hidden Browsers left for [`IDLE`] close.
    pub(super) fn close_idle_browsers(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        self.close_browsers_idle_at(now, cx);
    }

    pub(super) fn close_browsers_idle_at(&mut self, now: Instant, cx: &mut Context<Self>) {
        let gone = self.browser.kept.idle(now);
        if !gone.is_empty() {
            close_all(gone, cx);
            cx.notify();
        }
    }
}

/// Every minute, hidden Browsers left for [`IDLE`] close.
pub(super) fn close_idle_regularly(cx: &mut Context<Shell>) {
    if cfg!(test) {
        return;
    }
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(IDLE_CHECK).await;
            if this.update(cx, |shell, cx| shell.close_idle_browsers(cx)).is_err() {
                return;
            }
        }
    })
    .detach();
}
