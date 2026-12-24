//! Who notifies a phone that both a computer and a machine reach.
//!
//! A machine hands its moments to the computer paired with it
//! (`http_api::machine_alerts`), and it also reaches that person's phones by
//! itself (`phone_introductions`). The computer goes first: it asks which
//! phones already know, notifies the others and then says so. A phone it
//! introduced waits for that; with no computer following, or none saying it
//! in time (it sleeps, or could not send), the machine sends.
//!
//! The computer answers only once its own tries are over: in Orca the
//! mirroring desktop heard "not yet" while the host was still trying
//! (#43760, #68692). When only the answer is lost the phone rings twice,
//! which is better than never.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::{oneshot, Notify};

use crate::remote_push::PushMessage;

/// The moments remembered, for a computer that comes back (five minutes of
/// them, at most a hundred) and then some.
const KEPT: usize = 1024;

/// What the computer says of one moment.
#[derive(Debug, Serialize, Deserialize)]
pub struct Handled {
    /// The moment's key as the machine sent it.
    pub key: String,
    /// The public keys of the phones it notified, or kept quiet on purpose
    /// (the person is at it, or at the phone); none before it tries.
    pub phones: Vec<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Known {
    /// Phones that need nothing more: the machine notified them.
    pub notified: Vec<String>,
}

#[derive(Default)]
struct Moment {
    handled: HashSet<String>,
    sent: HashSet<String>,
    failed: HashSet<String>,
}

#[derive(Default)]
struct Moments {
    by_key: HashMap<String, Moment>,
    order: VecDeque<String>,
}

impl Moments {
    fn of(&mut self, key: &str) -> &mut Moment {
        if !self.by_key.contains_key(key) {
            self.order.push_back(key.to_string());
            if self.order.len() > KEPT {
                if let Some(old) = self.order.pop_front() {
                    self.by_key.remove(&old);
                }
            }
        }
        self.by_key.entry(key.to_string()).or_default()
    }
}

/// Resolves with the phones a moment did not get to.
type Outcome = oneshot::Receiver<HashSet<String>>;

pub struct PushHandoff {
    /// A key may repeat after a restart (the blockers count from zero).
    run: String,
    followers: AtomicUsize,
    moments: Mutex<Moments>,
    news: Notify,
    /// Who waits for this computer's own tries at a moment.
    waiting: Mutex<HashMap<String, oneshot::Sender<HashSet<String>>>>,
}

/// A computer following this one's moments, until dropped.
pub struct Follower(Arc<PushHandoff>);

impl Drop for Follower {
    fn drop(&mut self) {
        self.0.followers.fetch_sub(1, Ordering::SeqCst);
        // Nobody left to wait for.
        self.0.news.notify_waiters();
    }
}

impl Default for PushHandoff {
    fn default() -> Self {
        Self {
            run: uuid::Uuid::new_v4().simple().to_string(),
            followers: AtomicUsize::new(0),
            moments: Mutex::default(),
            news: Notify::new(),
            waiting: Mutex::default(),
        }
    }
}

impl PushHandoff {
    fn moments(&self) -> std::sync::MutexGuard<'_, Moments> {
        self.moments
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The key a computer gets for a moment of this one.
    pub fn outgoing_key(&self, key: &str) -> String {
        format!("{}:{key}", self.run)
    }

    pub fn follow(self: &Arc<Self>) -> Follower {
        self.followers.fetch_add(1, Ordering::SeqCst);
        Follower(self.clone())
    }

    pub fn followed(&self) -> bool {
        self.followers.load(Ordering::SeqCst) > 0
    }

    /// The computer took care of these phones; the answer is the ones this
    /// machine notified. A key from before a restart is unknown here.
    pub fn handled(&self, said: Handled) -> Known {
        let Some(key) = said
            .key
            .strip_prefix(&self.run)
            .and_then(|key| key.strip_prefix(':'))
        else {
            return Known::default();
        };
        let notified = {
            let mut moments = self.moments();
            let moment = moments.of(key);
            moment.handled.extend(said.phones);
            moment.sent.iter().cloned().collect()
        };
        self.news.notify_waiters();
        Known { notified }
    }

    /// Returns when every one of these is handled, nobody follows any more
    /// or `patience` is over.
    pub async fn wait(&self, messages: &[PushMessage], patience: Duration) {
        let settled = async {
            loop {
                let news = self.news.notified();
                tokio::pin!(news);
                // Listening before looking: nothing falls between the two.
                news.as_mut().enable();
                if !self.followed() || messages.iter().all(|message| self.is_handled(message)) {
                    return;
                }
                news.await;
            }
        };
        let _ = tokio::time::timeout(patience, settled).await;
    }

    fn is_handled(&self, message: &PushMessage) -> bool {
        self.moments()
            .by_key
            .get(&message.moment)
            .is_some_and(|moment| moment.handled.contains(&message.phone))
    }

    /// The ones no computer handled, now this machine's to send.
    pub fn take(&self, messages: Vec<PushMessage>) -> Vec<PushMessage> {
        let mut moments = self.moments();
        messages
            .into_iter()
            .filter(|message| {
                let moment = moments.of(&message.moment);
                let free = !moment.handled.contains(&message.phone);
                if free {
                    moment.sent.insert(message.phone.clone());
                }
                free
            })
            .collect()
    }

    /// It did not go out after all: a computer that comes back may send it.
    pub fn not_sent(&self, message: &PushMessage) {
        if let Some(moment) = self.moments().by_key.get_mut(&message.moment) {
            moment.sent.remove(&message.phone);
            moment.failed.insert(message.phone.clone());
        }
    }

    /// Before handing a moment to this computer's notifier: how it went.
    pub fn expect(&self, moment: &str) -> Outcome {
        let (tell, outcome) = oneshot::channel();
        let mut waiting = self
            .waiting
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        waiting.retain(|_, tell| !tell.is_closed());
        waiting.insert(moment.to_string(), tell);
        outcome
    }

    /// The notifier is done with these moments.
    pub fn finished(&self, moments: &[String]) {
        for key in moments {
            let tell = self
                .waiting
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .remove(key);
            if let Some(tell) = tell {
                let failed = self.moments().by_key.get(key).map(|m| m.failed.clone());
                let _ = tell.send(failed.unwrap_or_default());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(moment: &str, phone: &str) -> PushMessage {
        PushMessage {
            to: "ExponentPushToken[a]".into(),
            title: "DCC".into(),
            body: "Tarefa concluída".into(),
            data: serde_json::Value::Null,
            sound: "default",
            priority: "high",
            channel_id: "attention",
            device_id: phone.into(),
            phone: phone.into(),
            moment: moment.into(),
            introduced: true,
        }
    }

    fn handled(handoff: &PushHandoff, moment: &str, phones: &[&str]) -> Vec<String> {
        handoff
            .handled(Handled {
                key: handoff.outgoing_key(moment),
                phones: phones.iter().map(|phone| phone.to_string()).collect(),
            })
            .notified
    }

    #[test]
    fn whoever_comes_first_notifies_and_the_other_does_not() {
        let handoff = PushHandoff::default();
        // The computer first, for the phone it can notify.
        assert!(handled(&handoff, "t1", &["a"]).is_empty());
        let mine = handoff.take(vec![message("t1", "a"), message("t1", "b")]);
        assert_eq!(mine, [message("t1", "b")]);
        // The machine first: a computer that wakes up is told.
        assert_eq!(handoff.take(vec![message("t2", "a")]).len(), 1);
        assert_eq!(handled(&handoff, "t2", &["a", "b"]), ["a"]);
        // It failed: the computer may.
        handoff.not_sent(&message("t2", "a"));
        assert!(handled(&handoff, "t2", &["a"]).is_empty());
        // Another run's key says nothing of this one's moments.
        let other = Handled {
            key: "before:t3".into(),
            phones: vec!["a".into()],
        };
        assert!(handoff.handled(other).notified.is_empty());
        assert_eq!(handoff.take(vec![message("t3", "a")]).len(), 1);
    }

    #[test]
    fn old_moments_are_forgotten() {
        let handoff = PushHandoff::default();
        for n in 0..KEPT + 10 {
            handled(&handoff, &n.to_string(), &["a"]);
        }
        let moments = handoff.moments();
        assert_eq!((moments.by_key.len(), moments.order.len()), (KEPT, KEPT));
        assert!(!moments.by_key.contains_key("9") && moments.by_key.contains_key("10"));
    }

    #[tokio::test(start_paused = true)]
    async fn waits_only_while_a_computer_may_answer() {
        let handoff = Arc::new(PushHandoff::default());
        let patience = Duration::from_secs(10);
        let one = [message("t1", "a")];
        let start = tokio::time::Instant::now();
        // Nobody follows.
        handoff.wait(&one, patience).await;
        assert_eq!(start.elapsed(), Duration::ZERO);

        // It sleeps: its stream is open and it says nothing.
        let follower = handoff.follow();
        handoff.wait(&one, patience).await;
        assert_eq!(start.elapsed(), patience);

        // It answers after a second.
        let there = handoff.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(1)).await;
            handled(&there, "t1", &["a"]);
        });
        handoff.wait(&one, patience).await;
        assert_eq!(start.elapsed(), Duration::from_secs(11));

        // It goes away while the machine waits.
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(1)).await;
            drop(follower);
        });
        handoff.wait(&[message("t2", "a")], patience).await;
        assert_eq!(start.elapsed(), Duration::from_secs(12));
        assert!(!handoff.followed());
    }
}
