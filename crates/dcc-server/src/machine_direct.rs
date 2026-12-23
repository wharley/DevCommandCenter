//! The direct route to a machine (T3, Orca, Emdash, Synara, Zed): with an
//! SSH route (`machine_ssh`) its API answers through an `ssh -L` tunnel to
//! its own port, with its own key read once over SSH, instead of through
//! the relay. Calls that are not a paired desktop's (`path_allowed_for`)
//! and event streams stay on the relay, which is also the fallback: the
//! tunnel is opened in the background, and any failure of it sends the call
//! back to the relay and waits before trying SSH again.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::machine_link::LinkResponse;
use crate::machine_ssh;
use crate::pairing::ClientKind;
use crate::server_install::ssh::{self, Auth};

#[derive(Clone)]
struct Open {
    local: u16,
    key: String,
}

enum State {
    Opening,
    Open(Open),
    /// Failed at this time: the relay until a while has passed, longer each
    /// time in a row it fails.
    Failed(Instant, Duration),
}

/// A machine that restarted is back in seconds, and the relay is many times
/// slower; one that SSH does not reach is asked less and less.
const RETRY_FIRST: Duration = Duration::from_secs(5);
const RETRY_MOST: Duration = Duration::from_secs(5 * 60);

fn states() -> &'static Mutex<HashMap<String, State>> {
    static STATES: OnceLock<Mutex<HashMap<String, State>>> = OnceLock::new();
    STATES.get_or_init(Default::default)
}

fn set(machine_id: &str, state: State) {
    states()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(machine_id.to_string(), state);
}

/// How many times in a row the route failed, by machine; a call answered by
/// it starts over.
fn failures() -> &'static Mutex<HashMap<String, u32>> {
    static FAILURES: OnceLock<Mutex<HashMap<String, u32>>> = OnceLock::new();
    FAILURES.get_or_init(Default::default)
}

fn failed(machine_id: &str) {
    let mut failures = failures().lock().unwrap_or_else(|e| e.into_inner());
    let row = failures.entry(machine_id.to_string()).or_default();
    let wait = retry_after(*row);
    *row += 1;
    drop(failures);
    set(machine_id, State::Failed(Instant::now(), wait));
}

fn answered(machine_id: &str) {
    failures()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(machine_id);
}

fn retry_after(failures_before: u32) -> Duration {
    (RETRY_FIRST * 2u32.pow(failures_before.min(6))).min(RETRY_MOST)
}

/// Forgets the machine's tunnel (its route changed or it was removed).
pub fn forget(machine_id: &str) {
    answered(machine_id);
    states()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(machine_id);
}

/// The machine's port and key, from its `~/.dcc/http-config.json`.
pub fn read_config(text: &str) -> Option<(u16, String)> {
    let value: serde_json::Value = serde_json::from_str(text.trim()).ok()?;
    let port = u16::try_from(value.get("port")?.as_u64()?).ok()?;
    let key = value.get("api_key")?.as_str()?.to_string();
    (!key.is_empty()).then_some((port, key))
}

async fn open(dir: &Path, machine_id: &str) -> Result<Open, String> {
    let route = machine_ssh::route(dir, machine_id).ok_or("no route")?;
    let ran = ssh::run(
        dir,
        &route.target(),
        &Auth::Keys,
        "cat ~/.dcc/http-config.json",
        Duration::from_secs(20),
    )
    .await
    .map_err(|error| error.to_string())?;
    let (port, key) = read_config(&ran.stdout).ok_or("no DCC config on the machine")?;
    let local = crate::machine_ports::forward(dir, machine_id, &route, port).await?;
    Ok(Open { local, key })
}

/// Whether calls go by the direct route now, not by the relay.
pub fn is_open(machine_id: &str) -> bool {
    let states = states().lock().unwrap_or_else(|e| e.into_inner());
    matches!(states.get(machine_id), Some(State::Open(_)))
}

/// The open tunnel, or none (and one is opened in the background when
/// the machine has a route and none failed lately).
fn ready(machine_id: &str) -> Option<Open> {
    let mut states = states().lock().unwrap_or_else(|e| e.into_inner());
    match states.get(machine_id) {
        Some(State::Open(open)) => return Some(open.clone()),
        Some(State::Opening) => return None,
        Some(State::Failed(at, wait)) if at.elapsed() < *wait => return None,
        _ => {}
    }
    let dir = ssh::ssh_dir();
    machine_ssh::route(&dir, machine_id)?;
    states.insert(machine_id.to_string(), State::Opening);
    let id = machine_id.to_string();
    tokio::spawn(async move {
        match open(&dir, &id).await {
            Ok(open) => set(&id, State::Open(open)),
            Err(error) => {
                eprintln!("[DCC machines] no direct route to {id}: {error}");
                failed(&id);
            }
        }
    });
    None
}

/// One client for every call: a new one, and a new connection through the
/// tunnel, cost a third of a second each time.
fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            // Shorter than a server or a tunnel lets an idle one live.
            .pool_idle_timeout(Duration::from_secs(20))
            .tcp_nodelay(true)
            .build()
            .unwrap_or_default()
    })
}

/// One call by the direct route; none when it has to go by the relay.
pub async fn request(
    machine_id: &str,
    method: &str,
    path: &str,
    headers: &BTreeMap<String, String>,
    body: &[u8],
    deadline: Duration,
) -> Option<LinkResponse> {
    if !crate::remote_connector::path_allowed_for(path, ClientKind::Desktop) {
        return None;
    }
    let open = ready(machine_id)?;
    let method = reqwest::Method::from_bytes(method.as_bytes()).ok()?;
    let mut call = client()
        .request(method, format!("http://127.0.0.1:{}{path}", open.local))
        .timeout(deadline)
        .header("X-API-Key", &open.key)
        .body(body.to_vec());
    for (name, value) in headers {
        if !name.eq_ignore_ascii_case("x-api-key") && !name.eq_ignore_ascii_case("host") {
            call = call.header(name, value);
        }
    }
    let answer = match call.send().await {
        Ok(answer) => answer,
        Err(error) => {
            // The tunnel or the machine went: the relay, and SSH later.
            eprintln!("[DCC machines] direct route to {machine_id} failed: {error}");
            failed(machine_id);
            return None;
        }
    };
    answered(machine_id);
    let status = answer.status().as_u16();
    let headers = answer
        .headers()
        .iter()
        .filter_map(|(name, value)| Some((name.to_string(), value.to_str().ok()?.to_string())))
        .collect();
    let body = answer.bytes().await.ok()?.to_vec();
    Some(LinkResponse {
        status,
        headers,
        body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_machines_port_and_key_are_read_from_its_config() {
        let text = r#"{"port":9876,"api_key":"k-1","other":true}"#;
        assert_eq!(read_config(text), Some((9876, "k-1".into())));
        assert_eq!(read_config(r#"{"port":9876,"api_key":""}"#), None);
        assert_eq!(read_config("cat: no such file"), None);
    }

    #[test]
    fn it_is_tried_again_soon_then_less_and_less() {
        assert_eq!(retry_after(0), Duration::from_secs(5));
        assert_eq!(retry_after(1), Duration::from_secs(10));
        assert_eq!(retry_after(50), RETRY_MOST);
    }

    #[tokio::test]
    async fn a_machine_without_a_route_goes_by_the_relay() {
        let asked = request(
            "no-such-machine",
            "GET",
            "/api/v1/mobile/catalog",
            &BTreeMap::new(),
            &[],
            Duration::from_secs(1),
        )
        .await;
        assert!(asked.is_none());
        // Not a paired desktop's call: never direct.
        let hop = request(
            "no-such-machine",
            "GET",
            "/api/v1/machines",
            &BTreeMap::new(),
            &[],
            Duration::from_secs(1),
        )
        .await;
        assert!(hop.is_none());
    }
}
