//! What the quick composer was last pointed at, in `quick-composer.json`:
//! the computer, the project on each one, how a task runs there and whether
//! the project's linked folders come along. A project is kept with what a
//! launch needs, so the window opens ready before any list is read.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::machine_clone::Clonable;
use super::quick_composer::{LOCAL, WORKTREE};
use super::tasks::Project;

/// A machine's project as last picked there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Picked {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub display_name: String,
    pub root_path: String,
    pub base_branch: String,
    pub icon: Option<String>,
    pub color: Option<String>,
    /// Only on this Mac when it was picked: the machine clones it from here
    /// before the task starts.
    pub clone_url: Option<String>,
}

impl Picked {
    pub fn of(project: &Project) -> Self {
        Self {
            id: project.id.clone(),
            project_id: project.project_id.clone(),
            name: project.name.clone(),
            display_name: project.display_name.clone(),
            root_path: project.root_path.clone(),
            base_branch: project.base_branch.clone(),
            icon: project.icon.clone(),
            color: project.color.clone(),
            clone_url: None,
        }
    }

    pub fn to_clone(clonable: &Clonable) -> Self {
        Self {
            clone_url: Some(clonable.url.clone()),
            ..Self::of(&clonable.project)
        }
    }

    pub fn project(&self) -> Project {
        Project {
            id: self.id.clone(),
            project_id: self.project_id.clone(),
            name: self.name.clone(),
            display_name: self.display_name.clone(),
            root_path: self.root_path.clone(),
            base_branch: self.base_branch.clone(),
            icon: self.icon.clone(),
            color: self.color.clone(),
            pinned_at: None,
            missing: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Selection {
    /// "Sem projeto", on whatever computer: only a conversation.
    pub without_project: bool,
    /// This Mac's project.
    pub project_id: String,
    /// `isolationMode` by project (a machine's under its id, `mode_key`).
    pub modes: BTreeMap<String, String>,
    /// The machine the next task runs on; none is this Mac.
    pub machine: Option<String>,
    /// Each machine's project.
    pub on_machines: BTreeMap<String, Picked>,
    /// This Mac's projects whose linked folders stay out.
    pub without_linked: BTreeSet<String>,
}

impl Selection {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        std::fs::write(
            path,
            serde_json::to_vec(self).map_err(std::io::Error::other)?,
        )
    }

    /// The machine's project picked, when a machine is.
    pub fn picked(&self) -> Option<&Picked> {
        if self.without_project {
            return None;
        }
        self.on_machines.get(self.machine.as_ref()?)
    }

    fn mode_key(&self) -> String {
        match &self.machine {
            Some(machine) => format!(
                "{machine}/{}",
                self.picked().map_or("", |picked| &picked.project_id)
            ),
            None => self.project_id.clone(),
        }
    }

    /// `protectedWorktree` unless `localDirect` was picked for the project.
    /// A project the machine has to clone starts in a worktree there.
    /// A conversation is in its own folder.
    pub fn mode(&self) -> &'static str {
        if self.without_project {
            return LOCAL;
        }
        let local = self.modes.get(&self.mode_key()).map(String::as_str) == Some(LOCAL);
        if local && !self.clones() {
            LOCAL
        } else {
            WORKTREE
        }
    }

    pub fn set_mode(&mut self, local: bool) {
        let mode = if local { LOCAL } else { WORKTREE };
        self.modes.insert(self.mode_key(), mode.to_string());
    }

    pub fn clones(&self) -> bool {
        self.picked()
            .is_some_and(|picked| picked.clone_url.is_some())
    }

    /// Linked folders are this Mac's: a machine's task has none.
    pub fn includes_linked(&self) -> bool {
        !self.without_project
            && self.machine.is_none()
            && !self.without_linked.contains(&self.project_id)
    }

    pub fn set_linked(&mut self, include: bool) {
        if include {
            self.without_linked.remove(&self.project_id);
        } else {
            self.without_linked.insert(self.project_id.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_computer_keeps_its_own_project_and_mode() {
        // What an older version wrote still reads.
        let mut selection: Selection =
            serde_json::from_str(r#"{"projectId":"p","modes":{"p":"localDirect"}}"#).unwrap();
        assert_eq!(selection.mode(), LOCAL);
        assert!(selection.includes_linked());
        selection.machine = Some("m".into());
        assert_eq!(selection.picked(), None);
        // The same project id on the machine is another checkout.
        let picked = Picked {
            project_id: "p".into(),
            ..Picked::default()
        };
        selection.on_machines.insert("m".into(), picked);
        assert_eq!(selection.mode(), WORKTREE);
        assert!(!selection.includes_linked());
        selection.set_mode(true);
        assert_eq!(selection.mode(), LOCAL);
        // A clone starts in its worktree whatever was picked before.
        selection.on_machines.get_mut("m").unwrap().clone_url = Some("git@x:a/b".into());
        assert_eq!(selection.mode(), WORKTREE);
        selection.machine = None;
        selection.set_linked(false);
        assert!(!selection.includes_linked());
        // "Sem projeto" hides the projects kept, and gives them back.
        selection.without_project = true;
        selection.machine = Some("m".into());
        assert!(selection.picked().is_none() && !selection.clones());
        assert_eq!(selection.mode(), LOCAL);
        selection.without_project = false;
        assert!(selection.picked().is_some());
        let text = serde_json::to_string(&selection).unwrap();
        assert_eq!(serde_json::from_str::<Selection>(&text).unwrap(), selection);
    }
}
