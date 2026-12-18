//! Where a task lives and how to reach it: this Mac, or a paired machine
//! that owns it (`docs/PLANO_TAREFAS_NA_MAQUINA.md`, local). Every screen
//! of a task asks through this one value instead of reading the task's
//! path, as Orca's `RuntimeGitContext` carries its `RuntimeClientTarget`
//! (`runtime-git-client-context.ts`) and T3 every call's `environmentId`.

use super::desktop_api::{ApiError, DesktopApi};
use super::machines::{machine_of_path, machine_path, remote_path};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskPlace {
    /// The machine that owns the task; none for this Mac.
    pub machine: Option<String>,
    /// The task's folder where it lives (the machine's own path there).
    pub root: String,
    /// The task's id, the same on its machine.
    pub task: Option<String>,
}

impl TaskPlace {
    /// The place of a task by its stored folder. While machine tasks are
    /// still copied here (until F6), their folder says the machine.
    pub fn of(root_path: &str, task: Option<&str>) -> Option<Self> {
        let root_path = root_path.trim();
        if root_path.is_empty() {
            return None;
        }
        let task = task.map(str::to_string).filter(|id| !id.is_empty());
        Some(match machine_of_path(root_path) {
            Some(machine) => Self {
                root: remote_path(root_path)?,
                machine: Some(machine),
                task,
            },
            None => Self {
                machine: None,
                root: root_path.to_string(),
                task,
            },
        })
    }

    /// The machine a task's folder is on; none for this Mac.
    pub fn machine_of(root_path: &str) -> Option<String> {
        Self::of(root_path, None)?.machine
    }

    /// The machine that owns a task, by its id, as the task list last
    /// said; none for this Mac's own tasks.
    pub fn machine_of_task(task: &str) -> Option<String> {
        known().read().ok()?.get(task).cloned()
    }

    /// The task list says which tasks are on which machine; every list
    /// read replaces what it said before.
    pub fn remember_machines(tasks: impl IntoIterator<Item = (String, String)>) {
        if let Ok(mut known) = known().write() {
            *known = tasks.into_iter().collect();
        }
    }

    /// The folder as this app keeps it: the machine's path marked with the
    /// machine, or this Mac's own.
    pub fn path_here(&self) -> String {
        match &self.machine {
            Some(machine) => machine_path(machine, &self.root),
            None => self.root.clone(),
        }
    }

    pub fn is_local(&self) -> bool {
        self.machine.is_none()
    }

    /// The folder on this Mac; none for a task of a machine.
    pub fn local_root(&self) -> Option<&str> {
        self.is_local().then_some(self.root.as_str())
    }

    /// The API of the computer that has `folder` (as this app keeps it) and
    /// the folder's path there. `endpoint` is this Mac's API, when given.
    pub fn reach(
        folder: &str,
        endpoint: Option<DesktopApi>,
    ) -> Result<(DesktopApi, String), ApiError> {
        let here = endpoint
            .or_else(DesktopApi::load)
            .ok_or(ApiError::DesktopClosed)?;
        Ok(match Self::of(folder, None) {
            Some(Self {
                machine: Some(machine),
                root,
                ..
            }) => (here.on_machine(&machine), root),
            _ => (here, folder.to_string()),
        })
    }

    /// The API of the machine that owns the task; none for this Mac, whose
    /// reads stay on its own disk.
    pub fn machine_api(&self) -> Option<DesktopApi> {
        let machine = self.machine.as_deref()?;
        // Tests never reach this computer's running DCC.
        if cfg!(test) {
            return None;
        }
        DesktopApi::load().map(|api| api.on_machine(machine))
    }
}

/// Task id → its machine, from the task list.
fn known() -> &'static std::sync::RwLock<std::collections::HashMap<String, String>> {
    static KNOWN: std::sync::OnceLock<
        std::sync::RwLock<std::collections::HashMap<String, String>>,
    > = std::sync::OnceLock::new();
    KNOWN.get_or_init(Default::default)
}

#[cfg(test)]
mod tests {
    use super::TaskPlace;

    #[test]
    fn a_machines_folder_is_kept_here_as_it_came() {
        let here = "dcc-machine://m-1/home/dcc/app";
        assert_eq!(TaskPlace::of(here, None).unwrap().path_here(), here);
        assert_eq!(
            TaskPlace::of("/Users/me/app", None).unwrap().path_here(),
            "/Users/me/app"
        );
    }

    #[test]
    fn a_task_of_this_mac_reads_its_own_folder() {
        let place = TaskPlace::of("/Users/me/app", Some("t-1")).unwrap();
        assert!(place.is_local());
        assert_eq!(place.local_root(), Some("/Users/me/app"));
        assert_eq!(place.task.as_deref(), Some("t-1"));
    }

    #[test]
    fn a_task_of_a_machine_has_the_machine_s_own_folder() {
        let place = TaskPlace::of("dcc-machine://m-1/home/dcc/app", Some("t-2")).unwrap();
        assert_eq!(place.machine.as_deref(), Some("m-1"));
        assert_eq!(place.root, "/home/dcc/app");
        assert_eq!(place.local_root(), None);
    }

    #[test]
    fn a_folder_is_reached_on_the_computer_that_has_it() {
        let here = crate::data::desktop_api::DesktopApi::new(1, "k");
        let (api, root) = TaskPlace::reach("/Users/me/app", Some(here.clone())).unwrap();
        assert_eq!((api.machine(), root.as_str()), (None, "/Users/me/app"));
        let (api, root) = TaskPlace::reach("dcc-machine://m-1/home/dcc/app", Some(here)).unwrap();
        assert_eq!(
            (api.machine(), root.as_str()),
            (Some("m-1"), "/home/dcc/app")
        );
    }

    #[test]
    fn no_folder_is_no_place() {
        assert_eq!(TaskPlace::of("  ", None), None);
    }
}
