//! The last answer of a slow read, for whoever cannot wait for the next one.
//!
//! `known` answers at once with what was read last and reads again behind
//! it; `fresh` waits for an answer that is recent enough. The read runs once
//! at a time, whoever asks.
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct LatestRead<T> {
    last: Arc<Mutex<Option<(Instant, T)>>>,
    /// Held while the read runs.
    reading: Arc<tokio::sync::Mutex<()>>,
}

impl<T> Clone for LatestRead<T> {
    fn clone(&self) -> Self {
        Self {
            last: self.last.clone(),
            reading: self.reading.clone(),
        }
    }
}

impl<T> Default for LatestRead<T> {
    fn default() -> Self {
        Self {
            last: Arc::default(),
            reading: Arc::default(),
        }
    }
}

impl<T: Clone + Send + 'static> LatestRead<T> {
    /// What was read last, however old; `None` before the first read ends.
    /// Older than `max_age`, a new read starts behind this answer. It may
    /// block (git, the forge), so it takes no thread of the runtime.
    pub fn known<F, R>(&self, max_age: Duration, read: R) -> Option<T>
    where
        F: Future<Output = Result<T, String>>,
        R: FnOnce() -> F + Send + 'static,
    {
        if self.recent(max_age).is_none() {
            if let Ok(turn) = self.reading.clone().try_lock_owned() {
                let (this, runtime) = (self.clone(), tokio::runtime::Handle::current());
                tokio::task::spawn_blocking(move || {
                    let _turn = turn;
                    if let Ok(value) = runtime.block_on(read()) {
                        this.keep(value);
                    }
                });
            }
        }
        self.recent(Duration::MAX)
    }

    /// An answer no older than `max_age`, waiting for the read if needed.
    pub async fn fresh<F, R>(&self, max_age: Duration, read: R) -> Result<T, String>
    where
        F: Future<Output = Result<T, String>>,
        R: FnOnce() -> F,
    {
        if let Some(value) = self.recent(max_age) {
            return Ok(value);
        }
        let _turn = self.reading.lock().await;
        // The read waited for may have been this one.
        if let Some(value) = self.recent(max_age) {
            return Ok(value);
        }
        let value = read().await?;
        self.keep(value.clone());
        Ok(value)
    }

    fn recent(&self, max_age: Duration) -> Option<T> {
        let last = self.last.lock().ok()?;
        last.as_ref()
            .filter(|(at, _)| at.elapsed() < max_age)
            .map(|(_, value)| value.clone())
    }

    /// Keeps an answer read elsewhere, for the next `known`.
    pub fn keep(&self, value: T) {
        if let Ok(mut last) = self.last.lock() {
            *last = Some((Instant::now(), value));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    const LONG: Duration = Duration::from_secs(60);

    async fn settled(latest: &LatestRead<u32>) {
        drop(latest.reading.lock().await);
    }

    #[tokio::test]
    async fn the_known_answer_does_not_wait_and_one_read_runs_at_a_time() {
        let latest = LatestRead::<u32>::default();
        let reads = Arc::new(AtomicU32::new(0));
        let (open, gate) = tokio::sync::oneshot::channel::<()>();
        let counted = reads.clone();
        let first = latest.known(LONG, move || async move {
            let _ = gate.await;
            Ok(counted.fetch_add(1, Ordering::SeqCst) + 1)
        });
        assert_eq!(first, None);
        // Asked again while it reads: no second read.
        let counted = reads.clone();
        let again = latest.known(LONG, move || async move {
            Ok(counted.fetch_add(1, Ordering::SeqCst) + 1)
        });
        assert_eq!(again, None);
        open.send(()).unwrap();
        settled(&latest).await;
        assert_eq!(latest.known(LONG, || async { Ok(99) }), Some(1));
        assert_eq!(reads.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn an_old_answer_still_answers_and_a_failed_read_keeps_it() {
        let latest = LatestRead::default();
        latest.keep(1);
        let failed = latest.known(Duration::ZERO, || async { Err("offline".into()) });
        assert_eq!(failed, Some(1));
        settled(&latest).await;
        assert_eq!(latest.known(Duration::ZERO, || async { Ok(2) }), Some(1));
        settled(&latest).await;
        assert_eq!(latest.known(LONG, || async { Ok(3) }), Some(2));
    }

    #[tokio::test]
    async fn an_answer_read_elsewhere_is_the_known_one() {
        let latest = LatestRead::default();
        latest.keep(7);
        assert_eq!(latest.known(LONG, || async { Ok(8) }), Some(7));
    }

    #[tokio::test]
    async fn a_fresh_answer_waits_for_the_read_that_already_runs() {
        let latest = LatestRead::default();
        let (open, gate) = tokio::sync::oneshot::channel::<()>();
        latest.known(LONG, move || async move {
            let _ = gate.await;
            Ok(1)
        });
        let waiting = latest.fresh(LONG, || async { Ok(2) });
        let (fresh, _) = tokio::join!(waiting, async { open.send(()) });
        assert_eq!(fresh, Ok(1));
        // A failure is told, and the next one reads again.
        assert!(latest
            .fresh(Duration::ZERO, || async { Err("offline".into()) })
            .await
            .is_err());
        assert_eq!(
            latest.fresh(Duration::ZERO, || async { Ok(4) }).await,
            Ok(4)
        );
    }
}
