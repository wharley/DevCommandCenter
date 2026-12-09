//! The one live connection per browser process, reused across agent calls
//! and sessions so the person answers the browser's consent prompt once per
//! period of use, not once per action.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use super::connection::CdpConnection;
use super::discovery::{self, Endpoint};
use super::ChromeCdpError;

#[derive(Default)]
pub struct BrowserConnections {
    by_pid: tokio::sync::Mutex<HashMap<i32, Arc<CdpConnection>>>,
}

impl BrowserConnections {
    pub fn new() -> Self {
        Self::default()
    }

    /// The live connection to `pid`'s browser, opening one (and so asking
    /// the person) only when there is none, it expired, or the browser
    /// restarted its DevTools endpoint.
    pub async fn connection(
        &self,
        pid: i32,
        app_id: &str,
    ) -> Result<Arc<CdpConnection>, ChromeCdpError> {
        let endpoint = discovery::discover(pid, app_id).await?;
        self.reuse_or_open(endpoint).await
    }

    async fn reuse_or_open(
        &self,
        endpoint: Endpoint,
    ) -> Result<Arc<CdpConnection>, ChromeCdpError> {
        let mut by_pid = self.by_pid.lock().await;
        if let Some(existing) = by_pid.get(&endpoint.pid) {
            if !existing.is_closed()
                && !existing.expired(Instant::now())
                && existing.endpoint() == &endpoint
            {
                return Ok(existing.clone());
            }
            existing.close();
            by_pid.remove(&endpoint.pid);
        }
        let opened = Arc::new(CdpConnection::open(endpoint.clone()).await?);
        by_pid.insert(endpoint.pid, opened.clone());
        Ok(opened)
    }

    /// Closes connections past their limits, so an unused browser does not
    /// stay open to DCC.
    pub async fn prune(&self) {
        let now = Instant::now();
        self.by_pid.lock().await.retain(|_, connection| {
            let keep = !connection.is_closed() && !connection.expired(now);
            if !keep {
                connection.close();
            }
            keep
        });
    }

    /// Closes the connection to `pid` (its grant ended or was revoked).
    pub async fn forget(&self, pid: i32) {
        if let Some(connection) = self.by_pid.lock().await.remove(&pid) {
            connection.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome_cdp::connection::tests::fake_browser;

    #[tokio::test]
    async fn one_connection_is_kept_per_browser_until_it_closes_or_changes() {
        let pool = BrowserConnections::new();
        let endpoint = fake_browser(&[]).await;
        let first = pool.reuse_or_open(endpoint.clone()).await.unwrap();
        let again = pool.reuse_or_open(endpoint.clone()).await.unwrap();
        assert!(Arc::ptr_eq(&first, &again), "the same socket is reused");

        let restarted = Endpoint {
            path: "/devtools/browser/other".into(),
            ..endpoint.clone()
        };
        let fresh = pool.reuse_or_open(restarted).await.unwrap();
        assert!(!Arc::ptr_eq(&first, &fresh));
        assert!(first.is_closed(), "the old socket is closed");

        pool.forget(endpoint.pid).await;
        assert!(fresh.is_closed());
    }
}
