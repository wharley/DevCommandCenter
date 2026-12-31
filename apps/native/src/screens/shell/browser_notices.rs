//! The word that a machine's task opened a page, there or here: a
//! system notification while the person is in another app, as this Mac's
//! own tasks ask, and a toast with the way there while they are elsewhere in
//! DCC. Quiet when they are looking at it, and for a test they allowed.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{App, Context, Window};

use super::Shell;
use crate::data::browser_opens::OpenRequest;
use crate::i18n::{Args, Translate};
use crate::ui::Toaster;

const TOAST_LIFETIME: Duration = Duration::from_secs(8);
/// An agent going from page to page says it once in this long.
const QUIET: Duration = Duration::from_secs(120);

/// When each conversation last said it, by its id.
#[derive(Default)]
pub(super) struct BrowserNotices(HashMap<String, Instant>);

impl BrowserNotices {
    /// Whether to say it now; if so, it was said.
    fn due(&mut self, session: &str, now: Instant) -> bool {
        self.0
            .retain(|_, at| now.saturating_duration_since(*at) < QUIET);
        if self.0.contains_key(session) {
            return false;
        }
        self.0.insert(session.to_string(), now);
        true
    }
}

/// The page's site: its whole address may carry what is not for a banner.
fn site(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.rsplit_once('@').map_or(host, |(_, host)| host)
}

impl Shell {
    pub(super) fn machine_page_notice(
        &mut self,
        request: OpenRequest,
        in_sight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let looking = in_sight && crate::data::foreground::is_foreground(cx);
        let now = cx.background_executor().now();
        if looking || request.is_test() || !self.browser.notices.due(&request.session_id, now) {
            return;
        }
        let title = cx.t_with(
            "browser.machineOpened.title",
            &Args::default().with("machine", request.machine.clone()),
        );
        let task = self.sidebar.read(cx).task_name(&request.workspace_id);
        let body = match task {
            Some(task) => format!("{task} · {}", site(&request.url)),
            None => site(&request.url).to_string(),
        };
        // Says nothing while DCC is the app in front.
        crate::ui::attention::request_attention(&title, &body);
        if in_sight {
            return;
        }
        let (shell, window) = (cx.entity().downgrade(), window.window_handle());
        Toaster::info_action(
            title,
            body,
            cx.t("browser.machineOpened.show"),
            TOAST_LIFETIME,
            move |cx: &mut App| {
                let (shell, request) = (shell.clone(), request.clone());
                let _ = window.update(cx, |_, window, cx| {
                    let _ = shell.update(cx, |shell, cx| {
                        if request.here {
                            // Its Browser is open behind already.
                            shell.go_to_page(request, window, cx)
                        } else {
                            shell.open_approved(request, window, cx)
                        }
                    });
                });
            },
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_says_it_once_in_a_while() {
        let (mut notices, start) = (BrowserNotices::default(), Instant::now());
        assert!(notices.due("s-1", start));
        assert!(!notices.due("s-1", start + Duration::from_secs(60)));
        assert!(notices.due("s-2", start + Duration::from_secs(60)));
        assert!(notices.due("s-1", start + QUIET));
    }

    #[test]
    fn a_banner_names_the_site_and_nothing_else_of_the_address() {
        assert_eq!(site("https://vercel.com/login?next=%2Fa"), "vercel.com");
        assert_eq!(site("http://localhost:3000/"), "localhost:3000");
        assert_eq!(site("https://me:secret@example.com#x"), "example.com");
    }
}
