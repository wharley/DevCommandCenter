//! The machines' health on the Máquinas page (`crate::data::machine_health`):
//! the page that shows reads its machine every 5 s while the section is
//! open, the others every 20 s for the list's "memória 41%"; "Parar" stops a
//! task's turn and ends its processes there.

use crate::i18n::{heard, say_with};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use gpui::Context;

use super::super::Settings;
use super::machine_page::Choice;
use super::machines::Reach;
use crate::data::desktop_api::DesktopApi;
use crate::data::machine_health::{MachineHealth, TaskUse};
use crate::ui::Toaster;

/// This computer's key in `Health::read`.
pub(in crate::screens::settings) const THIS_MAC: &str = "this-mac";

const SHOWN_EVERY: Duration = Duration::from_secs(5);
const OTHERS_EVERY: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, PartialEq)]
pub(in crate::screens::settings) enum HealthRead {
    Read(MachineHealth),
    /// A DCC older than this page, or no answer.
    Failed(String),
}

#[derive(Default)]
pub(in crate::screens::settings) struct Health {
    pub(in crate::screens::settings) read: HashMap<String, HealthRead>,
    asking: HashSet<String>,
    shown_at: Option<Instant>,
    others_at: Option<Instant>,
    /// The task whose "Parar" runs.
    pub(super) stopping: Option<String>,
}

impl Settings {
    pub(super) fn health_api(&self, key: &str) -> Option<DesktopApi> {
        let api = self.general.api()?;
        Some(if key == THIS_MAC {
            api
        } else {
            api.on_machine(key)
        })
    }

    /// The key of the page that shows, when it has a health to read.
    pub(super) fn shown_health_key(&self) -> Option<String> {
        match &self.connections.machines.chosen {
            Some(Choice::Link) => None,
            Some(Choice::ThisMac) => Some(THIS_MAC.into()),
            _ => {
                let machine = self.shown_machine()?;
                self.online(&machine.id).then(|| machine.id.clone())
            }
        }
    }

    fn online(&self, id: &str) -> bool {
        matches!(
            self.connections.machines.reach.get(id),
            Some(Reach::Online(_))
        )
    }

    /// Each second while the section shows.
    pub(super) fn poll_machine_health(&mut self, cx: &mut Context<Self>) {
        let due = |at: Option<Instant>, every: Duration| at.is_none_or(|at| at.elapsed() >= every);
        let shown = self.shown_health_key();
        if due(self.connections.machines.health.shown_at, SHOWN_EVERY) {
            self.connections.machines.health.shown_at = Some(Instant::now());
            if let Some(key) = &shown {
                self.load_health(key.clone(), cx);
            }
        }
        if due(self.connections.machines.health.others_at, OTHERS_EVERY) {
            self.connections.machines.health.others_at = Some(Instant::now());
            let mut keys = vec![THIS_MAC.to_string()];
            keys.extend(
                self.connections
                    .machines
                    .list
                    .iter()
                    .filter(|machine| self.online(&machine.id))
                    .map(|machine| machine.id.clone()),
            );
            for key in keys.into_iter().filter(|key| Some(key) != shown.as_ref()) {
                self.load_health(key, cx);
            }
        }
    }

    pub(in crate::screens::settings) fn load_health(
        &mut self,
        key: String,
        cx: &mut Context<Self>,
    ) {
        let Some(api) = self.health_api(&key) else {
            return;
        };
        if !self.connections.machines.health.asking.insert(key.clone()) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { api.machine_health() })
                .await;
            let _ = this.update(cx, |settings, cx| {
                let health = &mut settings.connections.machines.health;
                health.asking.remove(&key);
                let read = match read {
                    Ok(read) => HealthRead::Read(read),
                    Err(error) => HealthRead::Failed(heard(&error.to_string())),
                };
                if health.read.get(&key) != Some(&read) {
                    health.read.insert(key, read);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// "Parar": the task's turn stops, then what it left running ends.
    pub(super) fn stop_task_on(&mut self, key: String, task: TaskUse, cx: &mut Context<Self>) {
        let Some(api) = self.health_api(&key) else {
            return;
        };
        if self.connections.machines.health.stopping.is_some() {
            return;
        }
        self.connections.machines.health.stopping = Some(task.workspace_id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let title = task.title.clone();
            let done = cx
                .background_executor()
                .spawn(async move {
                    if task.running
                        && let Some(session) = &task.session_id
                    {
                        let _ = api.abort(session);
                    }
                    api.stop_task_processes(&task.workspace_id)
                })
                .await;
            let _ = this.update(cx, |settings, cx| {
                settings.connections.machines.health.stopping = None;
                match done {
                    Ok(_) => Toaster::success(
                        say_with("machines.health.stopped", &[("title", &title)]),
                        cx,
                    ),
                    Err(error) => Toaster::error(heard(&error.to_string()), cx),
                }
                settings.load_health(key, cx);
                cx.notify();
            });
        })
        .detach();
    }
}
