//! "Abrir esta página no navegador deste Mac?": a machine's task opens pages
//! in the DCC Browser here, with the person's sign-ins, only after they
//! allow that task, once, whatever access its agent has. The answer is kept
//! on this computer: a machine cannot allow itself. It ends when the person
//! turns the agent's control off on one of its pages, and "Negar" is for
//! this time only.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use serde::Serialize;
use tokio::sync::oneshot;

use crate::agent_requests::now_ms;

/// A task whose agent needs no prompt goes on in its machine's own browser
/// when nobody answers here for this long.
pub const PREAPPROVED_ASK: Duration = Duration::from_secs(90);

/// Any other task is asked for this long here; half its request's time is
/// left for the machine's own card, which a phone paired with it shows too.
pub const ASK: Duration = Duration::from_secs(150);

/// The card, as the native app reads it beside the Browser's requests.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LendRequest {
    pub request_id: String,
    pub kind: &'static str,
    pub workspace_id: String,
    pub session_id: String,
    pub provider_id: String,
    /// The machine's name and id.
    pub machine: String,
    pub machine_id: String,
    pub url: String,
    pub reason: String,
    pub expires_at_ms: u64,
    /// It opens here, not on the machine.
    pub here: bool,
    /// The task was allowed before: nobody is taken to it.
    pub preapproved: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Allowed,
    Denied,
    Unanswered,
}

struct Pending {
    view: LendRequest,
    answer: oneshot::Sender<bool>,
}

#[derive(Default)]
struct State {
    /// (machine, task).
    allowed: BTreeSet<(String, String)>,
    pending: Vec<Pending>,
}

pub struct Permission {
    state: Mutex<State>,
    kept: Option<PathBuf>,
}

/// This computer's.
pub fn permission() -> &'static Permission {
    static PERMISSION: OnceLock<Permission> = OnceLock::new();
    PERMISSION.get_or_init(|| {
        let kept = (!cfg!(test))
            .then(|| std::env::var_os("HOME"))
            .flatten()
            .map(|home| PathBuf::from(home).join(".dcc/browser-lending.json"));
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

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn allowed(&self, machine: &str, task: &str) -> bool {
        self.lock()
            .allowed
            .contains(&(machine.to_string(), task.to_string()))
    }

    /// The person allows the task, or no longer does.
    pub fn set(&self, machine: &str, task: &str, allowed: bool) {
        let key = (machine.to_string(), task.to_string());
        self.change(&mut self.lock(), |tasks| {
            if allowed {
                tasks.insert(key);
            } else {
                tasks.remove(&key);
            }
        });
    }

    /// A machine that is no longer paired.
    pub fn forget_machine(&self, machine: &str) {
        self.change(&mut self.lock(), |tasks| {
            tasks.retain(|(of, _)| of != machine)
        });
    }

    fn change(&self, state: &mut State, act: impl FnOnce(&mut BTreeSet<(String, String)>)) {
        let mut next = state.allowed.clone();
        act(&mut next);
        if next == state.allowed {
            return;
        }
        // Not kept on disk, it holds until this DCC closes.
        if let Err(error) = self.write(&next) {
            eprintln!("[DCC][browser-lender] permission not kept: {error}");
        }
        state.allowed = next;
    }

    fn write(&self, allowed: &BTreeSet<(String, String)>) -> std::io::Result<()> {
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

    /// Asks the person until the request expires, unless the task is
    /// allowed already.
    pub async fn ask(&self, view: LendRequest) -> Decision {
        let id = view.request_id.clone();
        let wait = Duration::from_millis(view.expires_at_ms.saturating_sub(now_ms()));
        let answer = {
            let mut state = self.lock();
            let task = (view.machine_id.clone(), view.workspace_id.clone());
            if state.allowed.contains(&task) {
                return Decision::Allowed;
            }
            let (sender, answer) = oneshot::channel();
            state.pending.push(Pending {
                view,
                answer: sender,
            });
            answer
        };
        let decision = match tokio::time::timeout(wait, answer).await {
            Ok(Ok(true)) => Decision::Allowed,
            Ok(Ok(false)) => Decision::Denied,
            Ok(Err(_)) | Err(_) => Decision::Unanswered,
        };
        self.gone(&id);
        decision
    }

    /// The agent no longer waits for it: its card goes away.
    pub fn gone(&self, request_id: &str) {
        self.lock()
            .pending
            .retain(|pending| pending.view.request_id != request_id);
    }

    pub fn pending(&self) -> Vec<LendRequest> {
        let now = now_ms();
        self.lock()
            .pending
            .iter()
            .filter(|pending| pending.view.expires_at_ms > now && !pending.answer.is_closed())
            .map(|pending| pending.view.clone())
            .collect()
    }

    /// The person's answer to a card. "Permitir" stays for the task, and
    /// answers its other cards.
    pub fn answer(&self, request_id: &str, allow: bool) -> Result<(), String> {
        let mut state = self.lock();
        let task = state
            .pending
            .iter()
            .find(|pending| pending.view.request_id == request_id)
            .map(|pending| {
                (
                    pending.view.machine_id.clone(),
                    pending.view.workspace_id.clone(),
                )
            })
            .ok_or("Esse pedido não está mais aberto.")?;
        let (answered, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut state.pending)
            .into_iter()
            .partition(|pending| {
                pending.view.request_id == request_id
                    || (allow
                        && pending.view.machine_id == task.0
                        && pending.view.workspace_id == task.1)
            });
        state.pending = waiting;
        if allow {
            self.change(&mut state, |tasks| {
                tasks.insert(task);
            });
        }
        for pending in answered {
            let _ = pending.answer.send(allow);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn asked(id: &str, task: &str) -> LendRequest {
        LendRequest {
            request_id: id.into(),
            kind: "lend",
            workspace_id: task.into(),
            session_id: "s-1".into(),
            provider_id: "claude".into(),
            machine: "VPS".into(),
            machine_id: "m-1".into(),
            url: "https://vercel.com/".into(),
            reason: "ver o deploy".into(),
            expires_at_ms: now_ms() + 60_000,
            here: true,
            preapproved: false,
        }
    }

    fn ask(permission: &Arc<Permission>, view: LendRequest) -> tokio::task::JoinHandle<Decision> {
        let permission = permission.clone();
        tokio::spawn(async move { permission.ask(view).await })
    }

    async fn cards(permission: &Permission, count: usize) {
        while permission.pending().len() != count {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn a_task_is_asked_once_and_only_that_task() {
        let dir = tempfile::tempdir().unwrap();
        let kept = dir.path().join("lending.json");
        let permission = Arc::new(Permission::new(Some(kept.clone())));
        let first = ask(&permission, asked("r-1", "w-1"));
        let second = ask(&permission, asked("r-2", "w-1"));
        let other = ask(&permission, asked("r-3", "w-2"));
        cards(&permission, 3).await;
        permission.answer("r-1", true).unwrap();
        assert_eq!(first.await.unwrap(), Decision::Allowed);
        assert_eq!(second.await.unwrap(), Decision::Allowed);
        cards(&permission, 1).await;
        assert!(permission.answer("r-1", true).is_err(), "answered");
        permission.answer("r-3", false).unwrap();
        assert_eq!(other.await.unwrap(), Decision::Denied);
        assert!(!permission.allowed("m-1", "w-2"), "a no is for this time");
        // Kept, until the person takes it back.
        let kept = Permission::new(Some(kept));
        assert_eq!(kept.ask(asked("r-4", "w-1")).await, Decision::Allowed);
        assert!(!kept.allowed("m-2", "w-1"), "another machine");
        kept.set("m-1", "w-1", false);
        assert!(!kept.allowed("m-1", "w-1"));
    }

    #[tokio::test]
    async fn a_card_nobody_answers_or_waits_for_goes_away() {
        let permission = Arc::new(Permission::new(None));
        let waiting = ask(&permission, asked("r-1", "w-1"));
        cards(&permission, 1).await;
        permission.gone("r-1");
        assert_eq!(waiting.await.unwrap(), Decision::Unanswered);
        let mut late = asked("r-2", "w-1");
        late.expires_at_ms = now_ms() + 20;
        assert_eq!(permission.ask(late).await, Decision::Unanswered);
        assert!(permission.pending().is_empty());
    }
}
