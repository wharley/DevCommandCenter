//! What a tab's page does (loading, loaded, its title), told to the desktop
//! in the order the browser said it: on tasks of their own, "loaded" could
//! arrive before "loading" and an old title after the page's own.

use std::future::Future;

use tokio::sync::mpsc;

use crate::host::browser::HostBrowser;
use crate::http_api::{DesktopBrowser, PageReport};

pub struct Reports(mpsc::UnboundedSender<(u64, PageReport)>);

impl Reports {
    pub fn new(desktop: HostBrowser) -> Self {
        Self::with(move |token, report| {
            let told = desktop.report(token, report);
            async move {
                let _ = told.await;
            }
        })
    }

    fn with<F, Told>(tell: F) -> Self
    where
        F: Fn(u64, PageReport) -> Told + Send + 'static,
        Told: Future<Output = ()> + Send,
    {
        let (sender, mut waiting) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some((token, report)) = waiting.recv().await {
                tell(token, report).await;
            }
        });
        Self(sender)
    }

    /// Reports `report` of the tab the desktop knows by `token`.
    pub fn send(&self, token: u64, report: PageReport) {
        let _ = self.0.send((token, report));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    #[tokio::test]
    async fn a_slow_report_never_lets_the_next_one_pass() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let (done, mut finished) = mpsc::unbounded_channel();
        let kept = heard.clone();
        let reports = Reports::with(move |token, report| {
            let (kept, done) = (kept.clone(), done.clone());
            async move {
                if matches!(report, PageReport::Loading { .. }) {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                kept.lock().unwrap().push((token, format!("{report:?}")));
                let _ = done.send(());
            }
        });
        let url = "https://ex.com/".to_string();
        reports.send(1, PageReport::Loading { url: url.clone() });
        reports.send(
            1,
            PageReport::Title {
                title: "Docs".into(),
            },
        );
        reports.send(1, PageReport::Loaded { url });
        for _ in 0..3 {
            finished.recv().await;
        }
        let heard = heard.lock().unwrap();
        assert!(heard[0].1.starts_with("Loading"));
        assert!(heard[1].1.starts_with("Title"));
        assert!(heard[2].1.starts_with("Loaded"));
    }
}
