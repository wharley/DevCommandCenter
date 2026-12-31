//! A machine task's Browser is this Mac's, with the person's logins. The
//! addresses of the task's own servers (`localhost`) are the machine's:
//! their ports come here first, through the desktop, and an address that
//! cannot (another program of this Mac has the port) shows in the machine's
//! own browser, streamed, as does a page its agent already has there.

use gpui::{Context, Window};

use super::surface::BrowserSurface;

/// A server of the machine the address was read on.
pub(super) fn is_own_server(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| match url.host() {
        Some(url::Host::Domain(name)) => name == "localhost" || name.ends_with(".localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback() || ip.is_unspecified(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unspecified(),
        None => false,
    })
}

impl BrowserSurface {
    /// The page is the machine's, watched here.
    pub(crate) fn watches_machine(&self) -> bool {
        self.machine.is_some() || self.request.opened_there
    }

    /// Whether `url` is of a server that is not on this Mac yet.
    pub(super) fn needs_port(&self, url: &str) -> bool {
        self.machine_id.is_some()
            && self.machine.is_none()
            && self.page.is_some()
            && is_own_server(url)
    }

    /// The first page: made once the port is here.
    pub(super) fn bring_port_for_page(
        &mut self,
        url: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let brought = self.bring(&url, cx);
        self._port = Some(cx.spawn_in(window, async move |this, cx| {
            let here = brought.await;
            let _ = this.update_in(cx, |surface, window, cx| {
                surface.port_here = here;
                surface.pending = Some(url);
                if here {
                    surface.ensure_page(window, cx);
                    if surface.made_hidden && !surface.shown {
                        surface.place_out_of_view();
                    }
                } else {
                    surface.go_to_machine(true, cx);
                }
                cx.notify();
            });
        }));
    }

    /// The address bar: the page goes there once the port is here.
    pub(super) fn bring_port_to_go(&mut self, url: String, cx: &mut Context<Self>) {
        let brought = self.bring(&url, cx);
        self._port = Some(cx.spawn(async move |this, cx| {
            let here = brought.await;
            let _ = this.update(cx, |surface, cx| {
                if !here {
                    surface.pending = Some(url);
                    surface.go_to_machine(true, cx);
                } else if let Some(page) = &surface.page {
                    page.load_url(&url);
                }
                cx.notify();
            });
        }));
    }

    fn bring(&self, url: &str, cx: &mut Context<Self>) -> gpui::Task<bool> {
        let (api, task) = (self.bridge_api.clone(), self.request.workspace_id.clone());
        let url = url.to_string();
        cx.background_executor().spawn(async move {
            api.is_some_and(|api| match api.browser_machine_port(&task, &url) {
                Ok(()) => true,
                Err(error) => {
                    eprintln!("[dcc-native] machine port: {error}");
                    false
                }
            })
        })
    }

    /// This Mac's page gives way to the machine's, on the same address:
    /// asked for (`explicit`), or only when that one shows nothing yet.
    pub(super) fn go_to_machine(&mut self, explicit: bool, cx: &mut Context<Self>) {
        let Some(machine) = self.machine_id.clone() else {
            return;
        };
        let url = self
            .pending
            .take()
            .or_else(|| self.url.clone())
            .or_else(|| self.request.initial_url.clone())
            .unwrap_or_else(|| "about:blank".into());
        self.leave_page();
        self.open_machine_page(machine, url, explicit, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_tasks_own_servers_need_a_port() {
        for own in [
            "http://localhost:3000/a",
            "http://app.localhost:3000/",
            "http://127.0.0.1:5173/",
            "http://[::1]:8080/",
        ] {
            assert!(is_own_server(own), "{own}");
        }
        assert!(!is_own_server("https://vercel.com/"));
        assert!(!is_own_server("https://localhost.example.com/"));
    }
}
