//! "Usar o simulador deste Mac?": a machine's agents use it only after the
//! person allows that machine, once, in the card (here or on the phone) or
//! with the switch in Máquinas. The answer is kept on this Mac: a machine
//! cannot allow itself. "Negar" is for this time only.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde::Serialize;
use tokio::sync::oneshot;
use uuid::Uuid;

use crate::agent_requests::now_ms;

/// Long enough to come back to the computer or see the phone.
pub const ASK_FOR: Duration = Duration::from_secs(5 * 60);

/// The card, as the native app reads it beside the Browser's requests.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SimulatorRequest {
    pub request_id: String,
    pub kind: &'static str,
    pub workspace_id: String,
    pub session_id: String,
    pub provider_id: String,
    /// The machine's name.
    pub machine: String,
    /// `iPhone 17 Pro · iOS 26.5`.
    pub simulator: String,
    pub reason: String,
    pub expires_at_ms: u64,
}

/// What a machine's agent asks with.
#[derive(Clone, Debug, Default)]
pub struct Asked {
    pub workspace_id: String,
    pub session_id: String,
    pub provider_id: String,
    pub machine: String,
    pub simulator: String,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Allowed,
    Denied,
    TimedOut,
}

struct Pending {
    machine_id: String,
    view: SimulatorRequest,
    waiting: Vec<oneshot::Sender<bool>>,
}

#[derive(Default)]
struct State {
    allowed: BTreeSet<String>,
    pending: Vec<Pending>,
}

pub struct Permission {
    state: Mutex<State>,
    kept: Option<PathBuf>,
}

/// This Mac's.
pub fn permission() -> &'static Permission {
    static PERMISSION: OnceLock<Permission> = OnceLock::new();
    PERMISSION.get_or_init(|| {
        let kept = (!cfg!(test))
            .then(|| std::env::var_os("HOME"))
            .flatten()
            .map(|home| PathBuf::from(home).join(".dcc/simulator-lending.json"));
        Permission::new(kept)
    })
}

impl Permission {
    fn new(kept: Option<PathBuf>) -> Self {
        let allowed = kept
            .as_ref()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            state: Mutex::new(State {
                allowed,
                pending: Vec::new(),
            }),
            kept,
        }
    }

    pub fn allowed(&self, machine_id: &str) -> bool {
        self.state
            .lock()
            .is_ok_and(|state| state.allowed.contains(machine_id))
    }

    /// The switch in Máquinas, an allowed card, or a machine that is no
    /// longer paired. Turned on, it answers the card that waits.
    pub fn set(&self, machine_id: &str, allowed: bool) -> Result<(), String> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = state.allowed.clone();
        if allowed {
            next.insert(machine_id.to_string());
        } else {
            next.remove(machine_id);
        }
        if next != state.allowed {
            self.write(&next).map_err(|error| error.to_string())?;
            state.allowed = next;
        }
        if allowed {
            settle(&mut state, |pending| pending.machine_id == machine_id, true);
        }
        Ok(())
    }

    fn write(&self, allowed: &BTreeSet<String>) -> std::io::Result<()> {
        let Some(path) = &self.kept else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let partial = path.with_extension("json.partial");
        std::fs::write(&partial, serde_json::to_vec(allowed)?)?;
        std::fs::rename(partial, path)
    }

    /// Asks the person, unless the machine is allowed already. One card per
    /// machine: another of its tasks waits for the same answer.
    pub async fn ask(&self, machine_id: &str, asked: Asked) -> Decision {
        let answer = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if state.allowed.contains(machine_id) {
                return Decision::Allowed;
            }
            let now = now_ms();
            state
                .pending
                .retain(|pending| pending.view.expires_at_ms > now);
            let (sender, answer) = oneshot::channel();
            match state
                .pending
                .iter_mut()
                .find(|pending| pending.machine_id == machine_id)
            {
                Some(pending) => pending.waiting.push(sender),
                None => state.pending.push(Pending {
                    machine_id: machine_id.to_string(),
                    view: SimulatorRequest {
                        request_id: format!("sim-{}", Uuid::new_v4().simple()),
                        kind: "simulator",
                        workspace_id: asked.workspace_id,
                        session_id: asked.session_id,
                        provider_id: asked.provider_id,
                        machine: asked.machine,
                        simulator: asked.simulator,
                        reason: asked.reason,
                        expires_at_ms: now.saturating_add(ASK_FOR.as_millis() as u64),
                    },
                    waiting: vec![sender],
                }),
            }
            answer
        };
        match tokio::time::timeout(ASK_FOR, answer).await {
            Ok(Ok(true)) => Decision::Allowed,
            Ok(Ok(false)) => Decision::Denied,
            Ok(Err(_)) | Err(_) => Decision::TimedOut,
        }
    }

    /// The cards open now: the ones an agent still waits for.
    pub fn pending(&self) -> Vec<SimulatorRequest> {
        let now = now_ms();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.pending.retain(|pending| {
            pending.view.expires_at_ms > now
                && pending.waiting.iter().any(|waiting| !waiting.is_closed())
        });
        state
            .pending
            .iter()
            .map(|pending| pending.view.clone())
            .collect()
    }

    /// The person's answer to a card. "Permitir" stays for the machine.
    pub fn answer(&self, request_id: &str, allow: bool) -> Result<(), String> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let machine = state
            .pending
            .iter()
            .find(|pending| pending.view.request_id == request_id)
            .map(|pending| pending.machine_id.clone())
            .ok_or("Esse pedido não está mais aberto.")?;
        if allow {
            let mut next = state.allowed.clone();
            next.insert(machine);
            self.write(&next).map_err(|error| error.to_string())?;
            state.allowed = next;
        }
        settle(
            &mut state,
            |pending| pending.view.request_id == request_id,
            allow,
        );
        Ok(())
    }
}

fn settle(state: &mut State, which: impl Fn(&Pending) -> bool, allow: bool) {
    let pending = std::mem::take(&mut state.pending);
    for request in pending {
        if which(&request) {
            for waiting in request.waiting {
                let _ = waiting.send(allow);
            }
        } else {
            state.pending.push(request);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn asked(machine: &str) -> Asked {
        Asked {
            machine: machine.into(),
            session_id: "s-1".into(),
            reason: "ver a tela".into(),
            ..Asked::default()
        }
    }

    async fn card(permission: &Permission) -> SimulatorRequest {
        loop {
            if let Some(request) = permission.pending().pop() {
                return request;
            }
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn allowed_once_a_machine_does_not_ask_again() {
        let dir = tempfile::tempdir().unwrap();
        let kept = dir.path().join("lending.json");
        let permission = Arc::new(Permission::new(Some(kept.clone())));
        // Two of its tasks ask: one card, the same answer for both.
        let calls: Vec<_> = (0..2)
            .map(|_| {
                let permission = permission.clone();
                tokio::spawn(async move { permission.ask("m-1", asked("VPS")).await })
            })
            .collect();
        let request = card(&permission).await;
        tokio::task::yield_now().await;
        assert_eq!(permission.pending().len(), 1);
        assert_eq!(
            (request.kind, request.machine.as_str()),
            ("simulator", "VPS")
        );
        permission.answer(&request.request_id, true).unwrap();
        for call in calls {
            assert_eq!(call.await.unwrap(), Decision::Allowed);
        }
        assert!(permission.pending().is_empty());
        assert!(permission.answer(&request.request_id, true).is_err());
        assert!(Permission::new(Some(kept.clone())).allowed("m-1"), "kept");
        assert!(!permission.allowed("m-2"), "only that machine");
        // The switch turns it off, here and on disk.
        permission.set("m-1", false).unwrap();
        assert!(!Permission::new(Some(kept)).allowed("m-1"));
    }

    #[tokio::test]
    async fn a_no_is_for_this_time_and_the_switch_answers_the_card() {
        let permission = Arc::new(Permission::new(None));
        let ask = |permission: &Arc<Permission>| {
            let permission = permission.clone();
            tokio::spawn(async move { permission.ask("m-1", asked("VPS")).await })
        };
        let call = ask(&permission);
        let request = card(&permission).await;
        permission.answer(&request.request_id, false).unwrap();
        assert_eq!(call.await.unwrap(), Decision::Denied);
        assert!(!permission.allowed("m-1"));
        let call = ask(&permission);
        card(&permission).await;
        permission.set("m-1", true).unwrap();
        assert_eq!(call.await.unwrap(), Decision::Allowed);
    }

    #[tokio::test]
    async fn a_card_nobody_waits_for_goes_away() {
        let permission = Arc::new(Permission::new(None));
        let call = {
            let permission = permission.clone();
            tokio::spawn(async move { permission.ask("m-1", asked("VPS")).await })
        };
        card(&permission).await;
        call.abort();
        let _ = call.await;
        assert!(permission.pending().is_empty());
    }
}
