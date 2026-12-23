//! The machine's side: the agent's simulator calls, waiting for the Mac
//! that lends its own. A Mac is here while it listens on the calls' stream
//! (`stream`); when it leaves, the calls it had end at once.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

use dcc_tauri::device_routing::{set_lent, Lent};

/// A Mac that listens says it took a call within this; one that does not is
/// gone (asleep, its network dropped) before its stream says so.
const TAKEN_WITHIN: Duration = Duration::from_secs(10);

struct Lender {
    id: u64,
    calls: mpsc::UnboundedSender<Value>,
}

struct Waiting {
    lender: u64,
    taken: Option<oneshot::Sender<()>>,
    answer: oneshot::Sender<Value>,
}

#[derive(Default)]
struct State {
    /// The Macs listening, the last one to arrive answers.
    lenders: Vec<Lender>,
    next: u64,
    waiting: HashMap<String, Waiting>,
    /// The last Mac that lent its simulator here, by name.
    known: Option<String>,
}

#[derive(Default)]
pub struct Borrowed {
    state: Mutex<State>,
    /// Where `known` is kept, so the agents hear of the simulator (and that
    /// its Mac is away) after a restart too.
    kept: Option<PathBuf>,
}

/// The one of this process.
pub fn borrowed() -> &'static Borrowed {
    static BORROWED: OnceLock<Borrowed> = OnceLock::new();
    BORROWED.get_or_init(|| {
        let kept = (!cfg!(test))
            .then(|| std::env::var_os("HOME"))
            .flatten()
            .map(|home| PathBuf::from(home).join(".dcc/simulator-lender.json"));
        Borrowed::new(kept)
    })
}

/// A Mac listening; dropped, it left.
pub struct Listening {
    borrowed: &'static Borrowed,
    id: u64,
    pub calls: mpsc::UnboundedReceiver<Value>,
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.borrowed.left(self.id);
    }
}

impl Borrowed {
    fn new(kept: Option<PathBuf>) -> Self {
        let known = kept
            .as_ref()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|value| value["computer"].as_str().map(str::to_string));
        if known.is_some() {
            set_lent(Lent::Away);
        }
        Self {
            state: Mutex::new(State {
                known,
                ..State::default()
            }),
            kept,
        }
    }

    /// Whether some Mac lent its simulator to this machine, now or before.
    pub fn offered(&self) -> bool {
        self.state.lock().is_ok_and(|state| state.known.is_some())
    }

    /// `computer` listens for calls from here on.
    pub fn listen(&'static self, computer: &str) -> Listening {
        let (sender, calls) = mpsc::unbounded_channel();
        let id = self.arrive(computer, sender);
        Listening {
            borrowed: self,
            id,
            calls,
        }
    }

    fn arrive(&self, computer: &str, calls: mpsc::UnboundedSender<Value>) -> u64 {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.next += 1;
        let id = state.next;
        state.lenders.push(Lender { id, calls });
        if state.known.as_deref() != Some(computer) {
            state.known = Some(computer.to_string());
            if let Some(path) = &self.kept {
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = std::fs::write(path, json!({ "computer": computer }).to_string());
            }
        }
        set_lent(Lent::Here);
        id
    }

    /// The Mac stopped listening: its open calls end (their callers hear
    /// the closed channel).
    fn left(&self, id: u64) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.lenders.retain(|lender| lender.id != id);
        state.waiting.retain(|_, waiting| waiting.lender != id);
        if state.lenders.is_empty() {
            set_lent(Lent::Away);
            dcc_tauri::device_routing::set_device_panel_open(false);
        }
    }

    /// The Mac has the call and is on it.
    pub fn taken(&self, call: &str) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match state.waiting.get_mut(call) {
            Some(waiting) => {
                if let Some(taken) = waiting.taken.take() {
                    let _ = taken.send(());
                }
                true
            }
            None => false,
        }
    }

    /// The Mac's answer to a call; false when nobody waits for it any more.
    pub fn answered(&self, call: &str, result: Value) -> bool {
        let waiting = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .waiting
            .remove(call);
        waiting.is_some_and(|waiting| waiting.answer.send(result).is_ok())
    }

    fn away(&self) -> String {
        let computer = self
            .state
            .lock()
            .ok()
            .and_then(|state| state.known.clone())
            .unwrap_or_else(|| "the user's Mac".into());
        format!(
            "The iOS Simulator is on the user's Mac ({computer}), and DCC is not open there now. Tell the user, go on with what does not need the simulator, and do not retry in this turn."
        )
    }

    /// One `dcc_device_*` call, answered by the Mac: the MCP result, or why
    /// there is none.
    pub async fn call(
        &self,
        session_id: &str,
        name: &str,
        arguments: Option<Value>,
    ) -> Result<Value, String> {
        let id = Uuid::new_v4().simple().to_string();
        let (taken, was_taken) = oneshot::channel();
        let (answer, answered) = oneshot::channel();
        let lender = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let call = json!({
                "id": id,
                "sessionId": session_id,
                "name": name,
                "arguments": arguments,
            });
            let lender = state
                .lenders
                .iter()
                .rev()
                .find(|lender| lender.calls.send(call.clone()).is_ok())
                .map(|lender| lender.id);
            if let Some(lender) = lender {
                state.waiting.insert(
                    id.clone(),
                    Waiting {
                        lender,
                        taken: Some(taken),
                        answer,
                    },
                );
            }
            lender
        };
        let Some(lender) = lender else {
            return Err(self.away());
        };
        let _guard = Given {
            borrowed: self,
            id: &id,
        };
        if !matches!(
            tokio::time::timeout(TAKEN_WITHIN, was_taken).await,
            Ok(Ok(()))
        ) {
            self.left(lender);
            return Err(self.away());
        }
        answered.await.map_err(|_| self.away())
    }
}

/// The agent's call ended (answered, cancelled, timed out): nobody waits.
struct Given<'a> {
    borrowed: &'a Borrowed,
    id: &'a str,
}

impl Drop for Given<'_> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.borrowed.state.lock() {
            state.waiting.remove(self.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leak(kept: Option<PathBuf>) -> &'static Borrowed {
        Box::leak(Box::new(Borrowed::new(kept)))
    }

    #[tokio::test]
    async fn a_call_goes_to_the_mac_and_its_answer_comes_back() {
        let borrowed = leak(None);
        assert!(!borrowed.offered());
        let mut mac = borrowed.listen("Mac");
        assert!(borrowed.offered());
        let call = tokio::spawn(async move {
            borrowed
                .call("s-1", "dcc_device_tap", Some(json!({"x": 1, "y": 2})))
                .await
        });
        let asked = mac.calls.recv().await.unwrap();
        assert_eq!(asked["sessionId"], "s-1");
        assert_eq!(asked["arguments"]["x"], 1);
        let id = asked["id"].as_str().unwrap();
        assert!(borrowed.taken(id));
        assert!(borrowed.answered(id, json!({"ok": true})));
        assert_eq!(call.await.unwrap(), Ok(json!({"ok": true})));
        assert!(!borrowed.answered(id, json!({})), "nobody waits any more");
    }

    #[tokio::test]
    async fn the_agent_hears_at_once_that_the_mac_is_away() {
        let dir = tempfile::tempdir().unwrap();
        let kept = dir.path().join("lender.json");
        let borrowed = leak(Some(kept.clone()));
        let mut mac = borrowed.listen("Mac do Ana");
        // It leaves in the middle of a call.
        let call = tokio::spawn(async move { borrowed.call("s-1", "dcc_device_open", None).await });
        let asked = mac.calls.recv().await.unwrap();
        assert!(borrowed.taken(asked["id"].as_str().unwrap()));
        drop(mac);
        assert!(call.await.unwrap().unwrap_err().contains("Mac do Ana"));
        // The next call does not wait, and neither does one after a restart.
        assert!(borrowed.call("s-1", "dcc_device_open", None).await.is_err());
        let restarted = leak(Some(kept));
        assert!(restarted.offered());
        let said = restarted.call("s-1", "dcc_device_list", None).await;
        assert!(said.unwrap_err().contains("Mac do Ana"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_mac_that_never_takes_the_call_counts_as_gone() {
        let borrowed = leak(None);
        let _asleep = borrowed.listen("Mac");
        assert!(borrowed.call("s-1", "dcc_device_open", None).await.is_err());
    }
}
