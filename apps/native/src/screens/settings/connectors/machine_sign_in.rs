//! Signing in to a machine's connector from here: the machine starts the
//! sign-in (its PKCE and token stay there) and listens on its own loopback;
//! the page opens in this Mac's browser, which comes back to
//! `localhost:<port>` here. Before the page opens, that port is joined to
//! the machine's over its SSH route (`forward_machine_port`, as the agents'
//! sign-ins on Provedores do), so the way back reaches the machine. A
//! connector registered with a fixed address (Slack's own app) needs the
//! very same port here: when it is taken, the person is told why.

use crate::data::desktop_api::{ApiError, DesktopApi};

/// The port the sign-in comes back to, from the page's `redirect_uri`.
pub(super) fn way_back_port(authorization_url: &str) -> Option<u16> {
    let page = url::Url::parse(authorization_url).ok()?;
    let back = page
        .query_pairs()
        .find(|(name, _)| name == "redirect_uri")?
        .1
        .to_string();
    let back = url::Url::parse(&back).ok()?;
    matches!(back.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
        .then(|| back.port())
        .flatten()
}

/// Joins the way back to the machine; nothing for this computer's own
/// connectors. `busy` words the port taken here. Blocking.
pub(super) fn open_way_back(
    api: &DesktopApi,
    authorization_url: &str,
    busy: impl Fn(u16) -> String,
) -> Result<(), ApiError> {
    let Some(machine) = api.machine() else {
        return Ok(());
    };
    let Some(port) = way_back_port(authorization_url) else {
        return Ok(());
    };
    let here = DesktopApi::load()
        .ok_or(ApiError::DesktopClosed)?
        .forward_machine_port(machine, port)?;
    if here != port {
        return Err(ApiError::Failed(busy(port)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_way_back_is_read_from_the_page() {
        let page = "https://slack.com/oauth/v2_user/authorize?client_id=1&redirect_uri=http%3A%2F%2Flocalhost%3A46327%2Foauth%2Fmcp%2Fcallback&state=x";
        assert_eq!(way_back_port(page), Some(46327));
        let elsewhere =
            "https://example.com/authorize?redirect_uri=https%3A%2F%2Fapp.example.com%2Fcb";
        assert_eq!(way_back_port(elsewhere), None);
        assert_eq!(way_back_port("not a url"), None);
    }

    #[test]
    fn this_computers_connectors_need_no_way_back() {
        let api = DesktopApi::new(1, "k");
        let page = "https://x/authorize?redirect_uri=http%3A%2F%2F127.0.0.1%3A46327%2Fcb";
        assert!(open_way_back(&api, page, |port| port.to_string()).is_ok());
    }
}
