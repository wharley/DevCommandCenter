//! What the agents of a paired machine's tasks ask the person: to open a
//! page in the machine's own Browser, or to click something consequential
//! there. The machine keeps the requests, opens what is allowed and tells
//! this computer whenever its list changes (`event: agent-requests` on the
//! stream `machine_lists` follows); here they join this computer's own, for
//! the native card and the phone, with the machine's name, and the answer
//! goes back to the machine, where the first one wins.
//!
//! A machine that does not answer has none here: nobody could answer them.
//! Coming back, its list is read again.
//!
//! It also says when an allowed page opened there (`event: browser-opened`),
//! so the task's Browser panel shows it here, as a local task's does.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use super::*;
use crate::agent_requests::{now_ms, AgentRequestAnswer, AnswerOrigin};

/// The stream's event name for a page that opened on the machine.
pub(super) const OPENED: &str = "browser-opened";
/// The machine's list and its answers.
const PATH: &str = "/api/v1/mobile/agent-requests";
const DEADLINE: Duration = Duration::from_secs(15);

/// Each machine's open requests, stamped with the machine.
#[derive(Default)]
struct Requests(Mutex<HashMap<String, Vec<Value>>>);

impl Requests {
    /// Keeps a machine's list; true when it changed.
    fn set(&self, machine: &str, name: &str, data: &Value) -> bool {
        let list: Vec<Value> = data["requests"]
            .as_array()
            .into_iter()
            .flatten()
            // The apps a machine's agent could drive are not this person's
            // screen: only the Browser's requests come here.
            .filter(|request| {
                matches!(
                    request["kind"].as_str(),
                    Some("browserOpen" | "browserClick")
                )
            })
            .cloned()
            .map(|request| stamped(request, machine, name))
            .collect();
        let Ok(mut state) = self.0.lock() else {
            return false;
        };
        if state
            .get(machine)
            .map_or(list.is_empty(), |known| *known == list)
        {
            return false;
        }
        if list.is_empty() {
            state.remove(machine);
        } else {
            state.insert(machine.to_string(), list);
        }
        true
    }

    fn open_at(&self, now: u64) -> Vec<Value> {
        self.0
            .lock()
            .map(|state| {
                state
                    .values()
                    .flatten()
                    .filter(|request| request["expiresAtMs"].as_u64().unwrap_or(0) > now)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    fn machine_of(&self, request_id: &str) -> Option<String> {
        self.0.lock().ok()?.iter().find_map(|(machine, list)| {
            list.iter()
                .any(|request| request["requestId"] == request_id)
                .then(|| machine.clone())
        })
    }

    fn answered(&self, machine: &str, request_id: &str) {
        if let Ok(mut state) = self.0.lock() {
            if let Some(list) = state.get_mut(machine) {
                list.retain(|request| request["requestId"] != request_id);
            }
        }
    }
}

fn requests() -> &'static Requests {
    static REQUESTS: OnceLock<Requests> = OnceLock::new();
    REQUESTS.get_or_init(Requests::default)
}

fn stamped(mut value: Value, machine: &str, name: &str) -> Value {
    if let Some(value) = value.as_object_mut() {
        value.insert("machine".into(), json!(name));
        value.insert("machineId".into(), json!(machine));
    }
    value
}

fn name_of(machine: &str) -> String {
    super::machine_lists::lists()
        .all()
        .into_iter()
        .find(|tasks| tasks.machine == machine)
        .map(|tasks| tasks.name)
        .unwrap_or_default()
}

/// The machines' open requests, as the phone reads its own.
pub(super) fn waiting() -> Vec<Value> {
    requests().open_at(now_ms())
}

/// The same as the native card's stream says them.
pub(super) fn waiting_on_card() -> Vec<Value> {
    waiting().into_iter().map(on_card).collect()
}

fn on_card(mut request: Value) -> Value {
    if request["kind"] == "browserClick" {
        request["kind"] = json!("click");
    } else if let Some(request) = request.as_object_mut() {
        request.remove("kind");
    }
    request
}

/// The machine's list changed.
pub(super) fn receive(backend: &HttpBackend, machine: &str, data: &Value) {
    if requests().set(machine, &name_of(machine), data) {
        announce(backend);
    }
}

/// Reads the machine's list: what it asked before this computer listened.
pub(super) async fn read(backend: &HttpBackend, machine: &str) {
    let answer = backend
        .machines()
        .request_within(
            machine,
            "GET",
            &format!("{PATH}?own=1"),
            BTreeMap::new(),
            Vec::new(),
            DEADLINE,
        )
        .await;
    let list = answer
        .ok()
        .filter(|answer| (200..300).contains(&answer.status))
        .and_then(|answer| serde_json::from_slice::<Value>(&answer.body).ok());
    if let Some(list) = list {
        receive(backend, machine, &list);
    }
}

/// The machine does not answer, or is no longer paired.
pub(super) fn gone(backend: &HttpBackend, machine: &str) {
    receive(backend, machine, &Value::Null);
}

/// The phones read the list again. The event says only this computer's own
/// requests: another one paired with it must not take a machine's as its.
fn announce(backend: &HttpBackend) {
    let own = backend
        .agent_requests
        .get()
        .map(|source| source.pending())
        .unwrap_or_default();
    let _ = backend.events.send(HttpStreamItem {
        payload: HttpStreamPayload::AgentRequests(json!({ "requests": own })),
        durable: None,
    });
}

/// Answers a machine's request there; none when it is not a machine's.
/// The machine's own answer comes back as it is (409 says who was first).
pub(super) async fn answer(
    backend: &HttpBackend,
    request_id: &str,
    answer: &AgentRequestAnswer,
    by: AnswerOrigin,
) -> Option<Result<Response, HttpApiError>> {
    let machine = requests().machine_of(request_id)?;
    let by = match by {
        AnswerOrigin::Desktop => "?by=desktop",
        AnswerOrigin::Phone => "",
    };
    let sent = backend
        .machines()
        .request_within(
            &machine,
            "POST",
            &format!("{PATH}/{request_id}/respond{by}"),
            BTreeMap::from([(CONTENT_TYPE.as_str().to_string(), "application/json".into())]),
            json!({ "allow": answer.allow }).to_string().into_bytes(),
            DEADLINE,
        )
        .await;
    let sent = match sent {
        Ok(sent) => sent,
        Err(error) => {
            return Some(Err(HttpApiError::BadGateway(format!(
                "a máquina da tarefa não respondeu: {error}"
            ))))
        }
    };
    // Answered now, or before (409), or not open any more (404).
    if (200..300).contains(&sent.status) || matches!(sent.status, 404 | 409) {
        requests().answered(&machine, request_id);
        announce(backend);
    }
    let status = StatusCode::from_u16(sent.status).unwrap_or(StatusCode::BAD_GATEWAY);
    Some(Ok((
        status,
        [(CONTENT_TYPE, "application/json")],
        sent.body,
    )
        .into_response()))
}

/// Puts the pages this machine's Browser opened for its agents on its
/// stream, for the computer paired with it.
pub(super) fn relay_opened(events: tokio::sync::broadcast::Sender<HttpStreamItem>) {
    use tokio::sync::broadcast::error::RecvError;
    let mut opened = native_browser_opens().subscribe_shown();
    super::attention::spawn_background(async move {
        loop {
            match opened.recv().await {
                // One that came from a machine goes no further.
                Ok(page) if page.get("machine").is_some() => {}
                Ok(page) => {
                    let _ = events.send(HttpStreamItem {
                        payload: HttpStreamPayload::BrowserOpened(page),
                        durable: None,
                    });
                }
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return,
            }
        }
    });
}

/// A page `machine` opened for one of its agents: the native app shows it.
pub(super) fn opened(machine: &str, page: Value) {
    native_browser_opens().shown(stamped(page, machine, &name_of(machine)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(requests: Value) -> Value {
        json!({ "requests": requests })
    }

    #[test]
    fn a_machines_requests_wait_here_with_its_name_until_it_goes() {
        let kept = Requests::default();
        let asked = list(json!([
            { "requestId": "bo-1", "kind": "browserOpen", "url": "http://localhost:3000", "expiresAtMs": 100 },
            { "requestId": "bc-1", "kind": "browserClick", "label": "Pagar", "expiresAtMs": 200 },
            { "requestId": "cu-1", "kind": "computerControl", "expiresAtMs": 200 },
        ]));
        assert!(kept.set("m-1", "Servidor", &asked));
        assert!(!kept.set("m-1", "Servidor", &asked), "nothing new to say");
        let open = kept.open_at(50);
        assert_eq!(open.len(), 2);
        assert!(open.iter().all(|request| request["machine"] == "Servidor"));
        assert_eq!(kept.open_at(150).len(), 1, "an expired one is not offered");
        assert_eq!(kept.machine_of("bo-1").as_deref(), Some("m-1"));
        assert_eq!(kept.machine_of("cu-1"), None);
        kept.answered("m-1", "bo-1");
        assert_eq!(kept.machine_of("bo-1"), None);
        assert!(kept.set("m-1", "Servidor", &Value::Null), "out of reach");
        assert!(kept.open_at(0).is_empty());
        assert!(!kept.set("m-1", "Servidor", &Value::Null));
    }

    #[test]
    fn the_card_reads_a_machines_click_like_a_local_one() {
        assert_eq!(on_card(json!({ "kind": "browserClick" }))["kind"], "click");
        assert!(on_card(json!({ "kind": "browserOpen" }))
            .get("kind")
            .is_none());
    }
}
