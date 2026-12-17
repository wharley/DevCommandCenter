//! A machine keeps its own agent CLIs current
//! (`docs/mockups/provedores-preparar-maquina.html`, screen 5, local): "A
//! VPS confere e se atualiza sozinha entre tarefas, nunca com uma rodando".
//! `dcc serve` checks shortly after it starts and twice a day, or when the
//! paired desktop asks, and updates each CLI with a newer release through
//! `dcc_providers::cli_updates::run`, one at a time, only while no task has
//! a turn in flight; while one has, the update waits for it ("Depois da
//! tarefa atual"). Nothing is typed in a shell. The desktop reads how far
//! it got (`GET /api/v1/machine/cli-upkeep`). The app on a Mac does not run
//! this: there the person chooses in the card.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use dcc_providers::cli_updates::CliUpdate;
use futures_util::future::BoxFuture;
use serde::Serialize;
use tokio::sync::Notify;

/// The first check, once the server settled.
const FIRST_CHECK: Duration = Duration::from_secs(2 * 60);
const EVERY: Duration = Duration::from_secs(12 * 60 * 60);
/// A desktop asking again this soon reads the last check instead.
const FRESH: Duration = Duration::from_secs(10 * 60);
/// How often a waiting update looks whether the task ended.
const WAIT_STEP: Duration = Duration::from_secs(30);

/// What the loop needs from the machine; a test fakes it.
pub trait Machine: Send + Sync + 'static {
    /// The CLIs with a newer release.
    fn check(&self) -> BoxFuture<'_, Vec<CliUpdate>>;
    /// Updates one; the version it is on after, or why not.
    fn update<'a>(&'a self, update: &'a CliUpdate) -> BoxFuture<'a, Result<String, String>>;
    /// A task has a turn in flight.
    fn busy(&self) -> BoxFuture<'_, bool>;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum Row {
    /// Found; updates as soon as no task runs.
    Waiting,
    Updating,
    Updated { version: String },
    Failed { message: String },
    /// DCC cannot tell how it was installed: only a terminal updates it.
    Manual,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub installed: String,
    pub latest: String,
    #[serde(flatten)]
    pub row: Row,
    /// The check that found it.
    pub round: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// This server keeps its CLIs current (`dcc serve`); the app does not.
    pub auto: bool,
    pub checking: bool,
    /// An update waits for the task running now.
    pub busy: bool,
    /// Checks done so far.
    pub round: u64,
    /// Agent id → its entry.
    pub entries: BTreeMap<String, Entry>,
}

#[derive(Default)]
struct State {
    snapshot: Snapshot,
    /// What runs for each entry still to update.
    pending: BTreeMap<String, CliUpdate>,
    last_check: Option<Instant>,
    /// The desktop asked: a pass now, checking again unless just checked.
    asked: bool,
}

#[derive(Default)]
pub struct Upkeep {
    state: Mutex<State>,
    wake: Notify,
}

pub fn shared() -> Arc<Upkeep> {
    static SHARED: OnceLock<Arc<Upkeep>> = OnceLock::new();
    SHARED.get_or_init(|| Arc::new(Upkeep::default())).clone()
}

/// Starts keeping this machine's CLIs current, for the rest of the process.
pub fn start(machine: Arc<dyn Machine>) {
    let upkeep = shared();
    upkeep.lock().snapshot.auto = true;
    tokio::spawn(async move { upkeep.keep(machine).await });
}

impl Upkeep {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn snapshot(&self) -> Snapshot {
        self.lock().snapshot.clone()
    }

    /// A pass now, updating what is found as soon as no task runs. The
    /// card's look when the app opens (`force` false) reads a check of the
    /// last minutes again; the person's "Atualizar" (`force`) checks anew.
    pub fn ask(&self, force: bool) -> Snapshot {
        let snapshot = {
            let mut state = self.lock();
            if state.snapshot.auto {
                state.asked = true;
                if force {
                    state.last_check = None;
                }
                let fresh = state
                    .last_check
                    .is_some_and(|checked| checked.elapsed() < FRESH);
                state.snapshot.checking = !fresh;
            }
            state.snapshot.clone()
        };
        self.wake.notify_one();
        snapshot
    }

    async fn keep(self: Arc<Self>, machine: Arc<dyn Machine>) {
        let mut wait = FIRST_CHECK;
        loop {
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = self.wake.notified() => {}
            }
            wait = EVERY;
            self.round(machine.as_ref()).await;
        }
    }

    /// One pass: check when due, then update what waits.
    async fn round(&self, machine: &dyn Machine) {
        let due = {
            let mut state = self.lock();
            let asked = std::mem::take(&mut state.asked);
            // Each pass tries again what failed.
            for entry in state.snapshot.entries.values_mut() {
                if matches!(entry.row, Row::Failed { .. }) {
                    entry.row = Row::Waiting;
                }
            }
            let fresh = state
                .last_check
                .is_some_and(|checked| checked.elapsed() < FRESH);
            let due = !asked || !fresh;
            state.snapshot.checking = due;
            due
        };
        if due {
            let found = machine.check().await;
            self.found(found);
        }
        self.drain(machine).await;
    }

    fn found(&self, found: Vec<CliUpdate>) {
        let mut state = self.lock();
        let round = state.snapshot.round + 1;
        state.snapshot.round = round;
        state.snapshot.checking = false;
        state.last_check = Some(Instant::now());
        // Current again by other means (the person's terminal): gone.
        state.snapshot.entries.retain(|id, entry| {
            !matches!(entry.row, Row::Waiting | Row::Manual)
                || found.iter().any(|update| &update.provider_id == id)
        });
        for update in found {
            let id = update.provider_id.clone();
            let known = state.snapshot.entries.get(&id).is_some_and(|entry| {
                entry.latest == update.latest && !matches!(entry.row, Row::Manual)
            });
            if known {
                state.pending.insert(id, update);
                continue;
            }
            let row = if update.action.is_some() {
                Row::Waiting
            } else {
                Row::Manual
            };
            state.snapshot.entries.insert(
                id.clone(),
                Entry {
                    installed: update.installed.clone(),
                    latest: update.latest.clone(),
                    row,
                    round,
                },
            );
            state.pending.insert(id, update);
        }
    }

    /// The next entry to update, if one waits.
    fn next(&self) -> Option<CliUpdate> {
        let state = self.lock();
        state
            .snapshot
            .entries
            .iter()
            .find(|(_, entry)| entry.row == Row::Waiting)
            .and_then(|(id, _)| state.pending.get(id).cloned())
    }

    fn set(&self, id: &str, row: Row) {
        if let Some(entry) = self.lock().snapshot.entries.get_mut(id) {
            entry.row = row;
        }
    }

    async fn drain(&self, machine: &dyn Machine) {
        while let Some(update) = self.next() {
            if machine.busy().await {
                self.lock().snapshot.busy = true;
                tokio::select! {
                    _ = tokio::time::sleep(WAIT_STEP) => {}
                    _ = self.wake.notified() => {}
                }
                continue;
            }
            self.lock().snapshot.busy = false;
            let id = update.provider_id.clone();
            self.set(&id, Row::Updating);
            let row = match machine.update(&update).await {
                Ok(version) => Row::Updated { version },
                Err(message) => Row::Failed { message },
            };
            self.set(&id, row);
        }
        self.lock().snapshot.busy = false;
    }
}

/// The machine `dcc serve` runs on: the real CLIs, and its sessions' turns.
pub struct Live {
    pub sessions: dcc_tauri::state::SessionCommandState,
}

/// A CLI whose install the check cannot place (Codex's own installer puts
/// it under `~/.codex/packages/standalone`) updates by running its maker's
/// installer again, as "Preparar a máquina" installed it
/// (`machine_prepare::installer`): it lands on the newest release.
pub fn with_installer(mut update: CliUpdate) -> CliUpdate {
    let script = match update.action {
        None => crate::machine_prepare::installer(&update.provider_id),
        Some(_) => None,
    };
    if let Some(script) = script {
        update.action = Some(dcc_providers::cli_updates::UpdateAction {
            program: "/bin/bash".into(),
            args: vec![
                "-lc".into(),
                format!("export PATH=\"$HOME/.local/bin:$PATH\"\n{script}"),
            ],
            path_prepend: None,
        });
    }
    update
}

impl Machine for Live {
    fn check(&self) -> BoxFuture<'_, Vec<CliUpdate>> {
        Box::pin(async {
            dcc_providers::cli_updates::check_all()
                .await
                .into_iter()
                .map(with_installer)
                .collect()
        })
    }

    fn update<'a>(&'a self, update: &'a CliUpdate) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            dcc_providers::cli_updates::run(update)
                .await
                .map_err(|error| error.to_string())
        })
    }

    fn busy(&self) -> BoxFuture<'_, bool> {
        Box::pin(async move {
            // Unreadable counts as busy: never update under a running agent.
            self.sessions
                .active_turns()
                .await
                .map_or(true, |turns| !turns.is_empty())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_providers::cli_updates::UpdateAction;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn update(id: &str, latest: &str, action: bool) -> CliUpdate {
        CliUpdate {
            provider_id: id.into(),
            installed: "1.0.0".into(),
            latest: latest.into(),
            action: action.then(|| UpdateAction {
                program: "/bin/true".into(),
                args: vec![],
                path_prepend: None,
            }),
            terminal_command: format!("{id} update"),
        }
    }

    struct Fake {
        found: Mutex<Vec<CliUpdate>>,
        busy: AtomicBool,
        ran: Mutex<Vec<String>>,
        fail: &'static str,
    }

    impl Machine for Fake {
        fn check(&self) -> BoxFuture<'_, Vec<CliUpdate>> {
            let found = self.found.lock().unwrap().clone();
            Box::pin(async move { found })
        }
        fn update<'a>(&'a self, update: &'a CliUpdate) -> BoxFuture<'a, Result<String, String>> {
            self.ran.lock().unwrap().push(update.provider_id.clone());
            let failed = update.provider_id == self.fail;
            let latest = update.latest.clone();
            Box::pin(async move {
                if failed {
                    Err("sem rede".into())
                } else {
                    Ok(latest)
                }
            })
        }
        fn busy(&self) -> BoxFuture<'_, bool> {
            let busy = self.busy.load(Ordering::SeqCst);
            Box::pin(async move { busy })
        }
    }

    fn fake(found: Vec<CliUpdate>, fail: &'static str) -> Fake {
        Fake {
            found: Mutex::new(found),
            busy: AtomicBool::new(false),
            ran: Mutex::new(vec![]),
            fail,
        }
    }

    #[tokio::test]
    async fn what_is_found_is_updated_one_by_one_and_said() {
        let upkeep = Upkeep::default();
        let machine = fake(
            vec![
                update("claude_code", "2.1.352", true),
                update("codex", "0.99.1", true),
                update("cursor", "2026.12", false),
            ],
            "codex",
        );
        upkeep.round(&machine).await;
        let snapshot = upkeep.snapshot();
        assert_eq!(snapshot.round, 1);
        assert!(!snapshot.checking && !snapshot.busy);
        assert_eq!(
            snapshot.entries["claude_code"].row,
            Row::Updated {
                version: "2.1.352".into()
            }
        );
        assert_eq!(
            snapshot.entries["codex"].row,
            Row::Failed {
                message: "sem rede".into()
            }
        );
        // Without a way to update it, only the person's terminal can.
        assert_eq!(snapshot.entries["cursor"].row, Row::Manual);
        assert_eq!(*machine.ran.lock().unwrap(), vec!["claude_code", "codex"]);
        assert_eq!(
            serde_json::to_value(&snapshot.entries["claude_code"]).unwrap(),
            serde_json::json!({
                "installed": "1.0.0", "latest": "2.1.352",
                "state": "updated", "version": "2.1.352", "round": 1,
            })
        );
    }

    #[tokio::test(start_paused = true)]
    async fn an_update_waits_for_the_running_task() {
        let upkeep = Arc::new(Upkeep::default());
        let machine = Arc::new(fake(vec![update("claude_code", "2.1.352", true)], ""));
        machine.busy.store(true, Ordering::SeqCst);
        let running = {
            let (upkeep, machine) = (upkeep.clone(), machine.clone());
            tokio::spawn(async move { upkeep.round(machine.as_ref()).await })
        };
        tokio::time::sleep(Duration::from_secs(5)).await;
        let snapshot = upkeep.snapshot();
        assert!(snapshot.busy);
        assert_eq!(snapshot.entries["claude_code"].row, Row::Waiting);
        assert!(machine.ran.lock().unwrap().is_empty());
        // The task ended: the next look updates it.
        machine.busy.store(false, Ordering::SeqCst);
        tokio::time::sleep(WAIT_STEP).await;
        running.await.unwrap();
        let snapshot = upkeep.snapshot();
        assert!(!snapshot.busy);
        assert!(matches!(
            snapshot.entries["claude_code"].row,
            Row::Updated { .. }
        ));
    }

    #[tokio::test]
    async fn asking_again_retries_what_failed_without_checking_again() {
        let upkeep = Upkeep::default();
        upkeep.lock().snapshot.auto = true;
        let machine = fake(vec![update("codex", "0.99.1", true)], "codex");
        upkeep.round(&machine).await;
        assert!(matches!(
            upkeep.snapshot().entries["codex"].row,
            Row::Failed { .. }
        ));
        // The app's look right after: the same check, the failed one runs again.
        let asked = upkeep.ask(false);
        assert!(!asked.checking);
        upkeep.round(&machine).await;
        assert_eq!(upkeep.snapshot().round, 1);
        assert_eq!(*machine.ran.lock().unwrap(), vec!["codex", "codex"]);
        // The person's "Atualizar" checks anew, however recent the last.
        assert!(upkeep.ask(true).checking);
        upkeep.round(&machine).await;
        assert_eq!(upkeep.snapshot().round, 2);
        // The twice-a-day pass checks again; one updated meanwhile by the
        // person leaves, one that fails again stays to be read.
        *machine.found.lock().unwrap() = vec![
            update("codex", "0.99.1", true),
            update("cursor", "2026.12", false),
        ];
        upkeep.round(&machine).await;
        assert_eq!(upkeep.snapshot().entries["cursor"].row, Row::Manual);
        *machine.found.lock().unwrap() = vec![update("codex", "0.99.1", true)];
        upkeep.round(&machine).await;
        let snapshot = upkeep.snapshot();
        assert!(!snapshot.entries.contains_key("cursor"));
        assert!(matches!(snapshot.entries["codex"].row, Row::Failed { .. }));
    }

    #[test]
    fn a_cli_the_check_cannot_place_updates_with_its_installer() {
        let codex = with_installer(update("codex", "0.178.0", false));
        let action = codex.action.expect("the installer runs");
        assert_eq!(action.program, std::path::PathBuf::from("/bin/bash"));
        assert!(action.args[1].ends_with("curl -fsSL https://chatgpt.com/codex/install.sh | sh"));
        // One DCC does not install stays for the terminal.
        assert!(with_installer(update("opencode", "2", false)).action.is_none());
        // One the check knows keeps its own way.
        let claude = with_installer(update("claude_code", "2.1.352", true));
        assert_eq!(claude.action.unwrap().program, std::path::PathBuf::from("/bin/true"));
    }

    #[test]
    fn the_app_does_not_keep_them_itself() {
        let upkeep = Upkeep::default();
        let asked = upkeep.ask(true);
        assert!(!asked.auto && !asked.checking);
        assert!(!upkeep.lock().asked);
    }
}
