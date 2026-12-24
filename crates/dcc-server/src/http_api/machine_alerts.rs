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
//!
//! The machine reaches the phones this computer introduced to it as well, so
//! the computer says which moments it took care of (`push_handoff`): what it
//! could not notify, or does not answer in time, the machine does.

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::response::sse::Event;
use futures_util::StreamExt;
use serde_json::Value;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::mpsc;
use tokio_stream::wrappers::UnboundedReceiverStream;

use super::remote_devices::with_pairing_db;
use super::*;
use crate::pairing::ClientKind;
use crate::push_handoff::{Handled, Known, PushHandoff};
use crate::remote_push::{self, Attention, AttentionKind};

/// The stream's event name.
pub(super) const EVENT: &str = "attention";
const WORTH_SHOWING: Duration = Duration::from_secs(5 * 60);
const KEPT: usize = 100;
const HANDLED: &str = "/api/v1/machine/alerts/handled";
/// Half of what the machine waits: past it, better twice than never.
const ANSWER_DEADLINE: Duration = Duration::from_secs(5);
/// Longer than any try at notifying lasts.
const TRIES_DEADLINE: Duration = Duration::from_secs(120);
/// Moments of one machine asked about at a time.
const AT_ONCE: usize = 8;

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route(HANDLED, post(handled))
}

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
    handoff: Arc<PushHandoff>,
) {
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
            moment.key = handoff.outgoing_key(&moment.key);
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

/// The computer that follows this machine says how a moment went.
async fn handled(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Json(said): Json<Handled>,
) -> Result<Json<Known>, HttpApiError> {
    machine_phones::caller(&backend, device, ClientKind::Desktop).await?;
    let Some(hub) = backend.remote() else {
        return Ok(Json(Known::default()));
    };
    let mut answer = hub.push_handoff().handled(said);
    // Open on this machine, the app shows the moment itself.
    let phones = with_pairing_db(&backend, |conn| {
        crate::pairing::push_targets(conn, &remote_push::lease_time(chrono::Utc::now()))
    })
    .await?;
    answer.notified.extend(
        phones
            .into_iter()
            .filter(|phone| hub.device_in_foreground(&phone.device_id))
            .map(|phone| phone.phone),
    );
    Ok(Json(answer))
}

/// Takes the moments `machine` sends while its stream lasts, in order, to
/// what notifies this computer's phones.
pub(super) fn follow(backend: &Arc<HttpBackend>, machine: &str) -> mpsc::UnboundedSender<Value> {
    let (alerts, arrived) = mpsc::unbounded_channel();
    let (backend, machine) = (backend.clone(), machine.to_string());
    crate::runtime::spawn(async move {
        let moments = StreamExt::map(UnboundedReceiverStream::new(arrived), |alert| async {
            let moment = serde_json::from_value::<Attention>(alert).ok()?;
            let phones = phones_for(&backend, &moment).await;
            let notified = tell(&backend, &machine, &moment.key, &phones, Vec::new()).await;
            Some((moment, phones, notified))
        });
        moments
            .buffered(AT_ONCE)
            .for_each(|moment| async {
                if let Some((moment, phones, notified)) = moment {
                    notify(&backend, &machine, moment, phones, notified);
                }
            })
            .await;
    });
    alerts
}

/// Hands the moment to this computer's notifier and, when its tries are
/// over, tells the machine which phones it took care of.
fn notify(
    backend: &Arc<HttpBackend>,
    machine: &str,
    moment: Attention,
    phones: Vec<String>,
    notified: Vec<String>,
) {
    let key = moment.key.clone();
    let moment = received(machine, moment, notified);
    let outcome = backend
        .remote()
        .filter(|_| !phones.is_empty())
        .map(|hub| hub.push_handoff().expect(&moment.key));
    let _ = backend.attention.send(moment);
    let Some(outcome) = outcome else {
        return;
    };
    let (backend, machine) = (backend.clone(), machine.to_string());
    crate::runtime::spawn(async move {
        let Ok(Ok(failed)) = tokio::time::timeout(TRIES_DEADLINE, outcome).await else {
            return;
        };
        let done = phones.iter().filter(|phone| !failed.contains(*phone));
        let done = done.cloned().collect();
        tell(&backend, &machine, &key, &phones, done).await;
    });
}

/// A machine's moment as this computer notifies it.
fn received(machine: &str, mut moment: Attention, notified: Vec<String>) -> Attention {
    moment.key = format!("machine:{machine}:{}", moment.key);
    moment.about.get_or_insert_with(Default::default);
    moment.notified = notified;
    moment
}

/// The phones this moment is this computer's to take care of.
async fn phones_for(backend: &HttpBackend, moment: &Attention) -> Vec<String> {
    // Never notified: it only silences the "interrupted" that follows.
    if moment.kind == AttentionKind::LimitWait {
        return Vec::new();
    }
    let at_the_computer = backend.remote().is_some_and(|hub| hub.desktop_in_use());
    with_pairing_db(backend, move |conn| cared_for(conn, at_the_computer))
        .await
        .unwrap_or_default()
}

/// Says which of `phones` are `done`; returns the ones that already know.
/// A machine that does not answer (or is from before this) knows nothing.
async fn tell(
    backend: &HttpBackend,
    machine: &str,
    key: &str,
    phones: &[String],
    done: Vec<String>,
) -> Vec<String> {
    if phones.is_empty() {
        return Vec::new();
    }
    let said = Handled {
        key: key.to_string(),
        phones: done,
    };
    let Ok(body) = serde_json::to_vec(&said) else {
        return Vec::new();
    };
    let answer = backend
        .machines()
        .request_as_paired(machine, "POST", HANDLED, body, ANSWER_DEADLINE)
        .await;
    match answer {
        Ok(answer) if (200..300).contains(&answer.status) => {
            serde_json::from_slice::<Known>(&answer.body)
                .map(|known| known.notified)
                .unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

/// The phones this computer can notify; all of its own while the person is
/// at it, since then none should ring.
fn cared_for(
    conn: &rusqlite::Connection,
    at_the_computer: bool,
) -> Result<Vec<String>, crate::pairing::PairingError> {
    let own = crate::phone_introductions::own_phones(conn)?
        .into_iter()
        .map(|phone| phone.public_key);
    if at_the_computer {
        return Ok(own.collect());
    }
    let reached: HashSet<String> =
        crate::pairing::push_targets(conn, &remote_push::lease_time(chrono::Utc::now()))?
            .into_iter()
            .map(|target| target.phone)
            .collect();
    Ok(own.filter(|phone| reached.contains(phone)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn completed(turn: &str) -> Attention {
        Attention {
            kind: AttentionKind::Completed,
            session_id: "s1".into(),
            key: format!("turn:s1:{turn}"),
            about: None,
            notified: Vec::new(),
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
        let handoff = Arc::new(PushHandoff::default());
        relay(
            db_path.clone(),
            moments,
            events,
            recent.clone(),
            handoff.clone(),
        );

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

        // On the computer: under the machine's name, the same key each time,
        // and the machine knows its own by the key it gave.
        let sent: Attention = serde_json::from_value(alert).unwrap();
        assert_eq!(sent.key, handoff.outgoing_key("turn:s1:t2"));
        let first = received("m-1", sent.clone(), vec!["a".into()]);
        assert_eq!(
            (first.kind, first.session_id.as_str()),
            (AttentionKind::Completed, "s1")
        );
        assert!(first.key.starts_with("machine:m-1:") && first.key.ends_with("turn:s1:t2"));
        assert!(first.about.is_some());
        assert_eq!(received("m-1", sent, vec!["a".into()]), first);
        assert_eq!(first.notified, ["a"]);
    }

    #[test]
    fn a_computer_answers_for_the_phones_it_can_notify() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::pairing::ensure_pairing_schema(&conn).unwrap();
        let pair = |key: u8, platform: &str| {
            crate::pairing::register_relay_device(&conn, &[key; 32], "d", Some(platform), "FP")
                .unwrap()
        };
        let (rings, _silent, _computer) = (pair(1, "ios"), pair(2, "android"), pair(3, "macos"));
        let key = |byte: u8| crate::phone_introductions::encode_key(&[byte; 32]);
        assert!(cared_for(&conn, false).unwrap().is_empty());
        let until = remote_push::lease_time(chrono::Utc::now() + chrono::Duration::hours(48));
        crate::pairing::set_push_token(&conn, &rings, "ExponentPushToken[a]", None, &until)
            .unwrap();
        // Its token here ran out or never came: the machine notifies it.
        assert_eq!(cared_for(&conn, false).unwrap(), [key(1)]);
        // At the computer nobody rings.
        let mut all = cared_for(&conn, true).unwrap();
        all.sort();
        let mut expected = [key(1), key(2)];
        expected.sort();
        assert_eq!(all, expected);
    }
}
