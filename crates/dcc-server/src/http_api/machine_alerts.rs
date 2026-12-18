//! A machine's moments that notify phones, sent by the computer that has the
//! phones. A task on a machine asks for permission, finishes or fails
//! there, but the phones are paired with the person's computer: the machine
//! puts each moment on the stream that computer follows (`machine_lists`),
//! with what the text needs of the session, and the computer sends it under
//! its own rules (`remote_push`: presence, once per moment, rate).
//!
//! A computer that lost the machine for a moment gets what it missed when it
//! comes back, up to five minutes old (what Orca's push gives a notification
//! to still be worth showing); the key keeps it from notifying twice.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::response::sse::Event;
use serde_json::Value;
use tokio::sync::broadcast::{self, error::RecvError};

use super::{HttpStreamItem, HttpStreamPayload};
use crate::remote_push::{self, Attention};

/// The stream's event name.
pub(super) const EVENT: &str = "attention";
const WORTH_SHOWING: Duration = Duration::from_secs(5 * 60);
const KEPT: usize = 100;

/// The last moments of this computer.
#[derive(Default)]
pub(super) struct RecentAlerts(Mutex<VecDeque<(Instant, Value)>>);

impl RecentAlerts {
    fn keep(&self, at: Instant, alert: Value) {
        if let Ok(mut recent) = self.0.lock() {
            recent.push_back((at, alert));
            if recent.len() > KEPT {
                recent.pop_front();
            }
        }
    }

    /// What a computer that comes back may have missed, oldest first.
    pub(super) fn missed(&self) -> Vec<Value> {
        self.missed_at(Instant::now())
    }

    fn missed_at(&self, now: Instant) -> Vec<Value> {
        self.0
            .lock()
            .map(|recent| {
                recent
                    .iter()
                    .filter(|(at, _)| now.duration_since(*at) <= WORTH_SHOWING)
                    .map(|(_, alert)| alert.clone())
                    .collect()
            })
            .unwrap_or_default()
    }
}

pub(super) fn frame(alert: &Value) -> Event {
    Event::default().event(EVENT).data(alert.to_string())
}

/// Puts this computer's moments on its stream while a computer is paired
/// with it.
pub(super) fn relay(
    db_path: PathBuf,
    mut attention: broadcast::Receiver<Attention>,
    events: broadcast::Sender<HttpStreamItem>,
    recent: Arc<RecentAlerts>,
) {
    // A key may repeat after a restart (the blockers count from zero).
    let run = uuid::Uuid::new_v4().simple().to_string();
    super::attention::spawn_background(async move {
        loop {
            let moment = match attention.recv().await {
                Ok(moment) => moment,
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return,
            };
            let db_path = db_path.clone();
            let relayed = tokio::task::spawn_blocking(move || {
                let conn = rusqlite::Connection::open(&db_path).ok()?;
                // One that came from a machine goes no further.
                if moment.about.is_some() || !crate::pairing::has_paired_computer(&conn).ok()? {
                    return None;
                }
                remote_push::relayed(&db_path, moment)
            })
            .await;
            let Ok(Some(mut moment)) = relayed else {
                continue;
            };
            moment.key = format!("{run}:{}", moment.key);
            let Ok(alert) = serde_json::to_value(&moment) else {
                continue;
            };
            recent.keep(Instant::now(), alert.clone());
            let _ = events.send(HttpStreamItem {
                payload: HttpStreamPayload::Attention(alert),
                durable: None,
            });
        }
    });
}

/// A moment `machine` sent, handed to what notifies this computer's phones.
pub(super) fn receive(attention: &broadcast::Sender<Attention>, machine: &str, alert: Value) {
    let Ok(mut moment) = serde_json::from_value::<Attention>(alert) else {
        return;
    };
    moment.key = format!("machine:{machine}:{}", moment.key);
    moment.about.get_or_insert_with(Default::default);
    let _ = attention.send(moment);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote_push::AttentionKind;
    use serde_json::json;

    fn completed(turn: &str) -> Attention {
        Attention {
            kind: AttentionKind::Completed,
            session_id: "s1".into(),
            key: format!("turn:s1:{turn}"),
            about: None,
        }
    }

    #[test]
    fn a_computer_that_comes_back_gets_only_what_is_still_worth_showing() {
        let recent = RecentAlerts::default();
        let start = Instant::now();
        recent.keep(start, json!("old"));
        recent.keep(start + Duration::from_secs(200), json!("fresh"));
        let later = start + Duration::from_secs(400);
        assert_eq!(recent.missed_at(later), [json!("fresh")]);
        for n in 0..KEPT + 5 {
            recent.keep(later, json!(n));
        }
        assert_eq!(recent.missed_at(later).len(), KEPT);
    }

    #[tokio::test]
    async fn a_machine_hands_its_moments_to_its_computer_once_each() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("db.sqlite");
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        crate::pairing::ensure_pairing_schema(&conn).unwrap();
        let (attention, moments) = broadcast::channel(8);
        let (events, mut stream) = broadcast::channel(8);
        let recent = Arc::new(RecentAlerts::default());
        relay(db_path.clone(), moments, events, recent.clone());

        // Nobody to tell: a phone alone gets its notification from here.
        attention.send(completed("t1")).unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(recent.missed().is_empty());

        crate::pairing::register_relay_device(&conn, &[7; 32], "Mac", Some("macos"), "AAAA")
            .unwrap();
        attention.send(completed("t2")).unwrap();
        let item = tokio::time::timeout(Duration::from_secs(5), stream.recv())
            .await
            .unwrap()
            .unwrap();
        let HttpStreamPayload::Attention(alert) = item.payload else {
            panic!("{item:?}");
        };
        assert_eq!(recent.missed(), vec![alert.clone()]);

        // On the computer: under the machine's name, the same key each time.
        let (here, mut arrived) = broadcast::channel(8);
        receive(&here, "m-1", alert.clone());
        receive(&here, "m-1", alert);
        receive(&here, "m-1", json!({ "kind": "unheard-of" }));
        let first = arrived.recv().await.unwrap();
        assert_eq!(
            (first.kind, first.session_id.as_str()),
            (AttentionKind::Completed, "s1")
        );
        assert!(first.key.starts_with("machine:m-1:") && first.key.ends_with("turn:s1:t2"));
        assert!(first.about.is_some());
        assert_eq!(arrived.recv().await.unwrap(), first);
        assert!(arrived.try_recv().is_err());
    }
}
