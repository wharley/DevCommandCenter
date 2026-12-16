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
    /// Failed at this time: the relay until a while has passed.
    Failed(Instant),
}

const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);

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

/// Forgets the machine's tunnel (its route changed or it was removed).
pub fn forget(machine_id: &str) {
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

/// The open tunnel, or none (and one is opened in the background when
/// the machine has a route and none failed lately).
fn ready(machine_id: &str) -> Option<Open> {
    let mut states = states().lock().unwrap_or_else(|e| e.into_inner());
    match states.get(machine_id) {
        Some(State::Open(open)) => return Some(open.clone()),
        Some(State::Opening) => return None,
        Some(State::Failed(at)) if at.elapsed() < RETRY_AFTER => return None,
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
                set(&id, State::Failed(Instant::now()));
            }
        }
    });
    None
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
    let client = reqwest::Client::builder().timeout(deadline).build().ok()?;
    let method = reqwest::Method::from_bytes(method.as_bytes()).ok()?;
    let mut call = client
        .request(method, format!("http://127.0.0.1:{}{path}", open.local))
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
            set(machine_id, State::Failed(Instant::now()));
            return None;
        }
    };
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
