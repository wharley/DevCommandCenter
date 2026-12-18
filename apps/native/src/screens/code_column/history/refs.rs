//! A commit's refs as the row's chips: the task's branch first, then its
//! base, a branch that is another task (with that task's mascot), the
//! rest, tags last. A remote that sits where its local branch does adds
//! nothing and is left out.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use dcc_core::domain::git_history::{GitRef, GitRefKind};

use crate::data::task_place::TaskPlace;
use crate::screens::sidebar::Sidebar;

/// Another task whose worktree has a branch out.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SiblingTask {
    pub id: String,
    pub name: String,
    pub running: bool,
    pub icon: Option<String>,
    pub color: Option<String>,
    /// The project's folder (its mascot's seed).
    pub seed: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ChipKind {
    Task,
    Base,
    Sibling(SiblingTask),
    Other,
    Tag,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Chip {
    pub label: String,
    pub kind: ChipKind,
}

/// What the chips are told apart by.
pub(crate) struct ChipContext<'a> {
    pub branch: Option<&'a str>,
    pub base: Option<&'a str>,
    /// Branch → the other task that has it out.
    pub siblings: &'a HashMap<String, SiblingTask>,
}

fn rank(kind: &ChipKind) -> u8 {
    match kind {
        ChipKind::Task => 0,
        ChipKind::Base => 1,
        ChipKind::Sibling(_) => 2,
        ChipKind::Other => 3,
        ChipKind::Tag => 4,
    }
}

pub(crate) fn chips(refs: &[GitRef], context: &ChipContext) -> Vec<Chip> {
    let locals: Vec<&str> = refs
        .iter()
        .filter(|r| matches!(r.kind, GitRefKind::Head | GitRefKind::Branch))
        .map(|r| r.name.as_str())
        .collect();
    let mut chips: Vec<Chip> = refs
        .iter()
        .filter_map(|r| {
            let kind = match r.kind {
                // A detached HEAD names no branch.
                GitRefKind::Head if r.name == "HEAD" => return None,
                GitRefKind::Tag => ChipKind::Tag,
                GitRefKind::Remote => {
                    let local = r.name.split_once('/').map_or("", |(_, name)| name);
                    if locals.contains(&local) {
                        return None;
                    }
                    if Some(local) == context.branch {
                        ChipKind::Task
                    } else if Some(local) == context.base {
                        ChipKind::Base
                    } else {
                        ChipKind::Other
                    }
                }
                GitRefKind::Head | GitRefKind::Branch => {
                    if Some(r.name.as_str()) == context.branch {
                        ChipKind::Task
                    } else if Some(r.name.as_str()) == context.base {
                        ChipKind::Base
                    } else if let Some(task) = context.siblings.get(&r.name) {
                        ChipKind::Sibling(task.clone())
                    } else {
                        ChipKind::Other
                    }
                }
            };
            Some(Chip {
                label: r.name.clone(),
                kind,
            })
        })
        .collect();
    chips.sort_by_key(|chip| rank(&chip.kind));
    chips
}

fn same(path: &str) -> PathBuf {
    Path::new(path)
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from(path))
}

/// A checkout as one place: the machine it is on and its folder there
/// (a folder of this Mac by its real path).
fn checkout(machine: Option<&str>, path: &str) -> (Option<String>, PathBuf) {
    match machine {
        Some(machine) => (Some(machine.to_string()), PathBuf::from(path)),
        None => (None, same(path)),
    }
}

/// The worktrees' branches that are another task's, as the sidebar lists
/// it (the checkout on screen left out). The worktrees are of the task's
/// own place: a machine's are matched with that machine's tasks.
pub(crate) fn siblings(
    worktrees: &HashMap<String, String>,
    own: Option<&TaskPlace>,
    sidebar: &Sidebar,
) -> HashMap<String, SiblingTask> {
    let machine = own.and_then(|own| own.machine.as_deref());
    let own = own.map(|own| checkout(machine, &own.root));
    let tasks: Vec<((Option<String>, PathBuf), &crate::data::tasks::TaskSummary)> = sidebar
        .tasks()
        .iter()
        .filter(|task| task.status.is_selectable())
        .filter_map(|task| {
            let folder = task.worktree_path.as_deref().unwrap_or(&task.root_path);
            let place = TaskPlace::of(folder, None)?;
            Some((checkout(place.machine.as_deref(), &place.root), task))
        })
        .collect();
    worktrees
        .iter()
        .filter_map(|(branch, path)| {
            let path = checkout(machine, path);
            if Some(&path) == own.as_ref() {
                return None;
            }
            let (_, task) = tasks.iter().find(|(checkout, _)| *checkout == path)?;
            // A machine's task shows its project as the list does.
            let project = sidebar.project_for(task);
            let running = sidebar
                .task_checkout(&task.id)
                .is_some_and(|checkout| checkout.turn_open);
            Some((
                branch.clone(),
                SiblingTask {
                    id: task.id.clone(),
                    name: task.name.clone(),
                    running,
                    icon: project.and_then(|p| p.icon.clone()),
                    color: project.and_then(|p| p.color.clone()),
                    seed: project.map_or_else(
                        || task.root_path.clone(),
                        |project| project.root_path.clone(),
                    ),
                },
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(name: &str, kind: GitRefKind) -> GitRef {
        GitRef {
            name: name.into(),
            kind,
        }
    }

    #[test]
    fn the_task_comes_first_and_a_remote_in_step_is_left_out() {
        let mut siblings = HashMap::new();
        siblings.insert(
            "feat/x".to_string(),
            SiblingTask {
                id: "t2".into(),
                name: "Outra".into(),
                running: true,
                icon: None,
                color: None,
                seed: "/repo".into(),
            },
        );
        let context = ChipContext {
            branch: Some("fix/a"),
            base: Some("main"),
            siblings: &siblings,
        };
        let refs = [
            r("v1", GitRefKind::Tag),
            r("origin/main", GitRefKind::Remote),
            r("feat/x", GitRefKind::Branch),
            r("fix/a", GitRefKind::Head),
            r("origin/fix/a", GitRefKind::Remote),
            r("main", GitRefKind::Branch),
            r("spike", GitRefKind::Branch),
            r("HEAD", GitRefKind::Head),
        ];
        let found = chips(&refs, &context);
        let labels: Vec<&str> = found.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["fix/a", "main", "feat/x", "spike", "v1"]);
        assert!(matches!(&found[2].kind, ChipKind::Sibling(task) if task.running));
        let ahead = chips(&[r("origin/fix/a", GitRefKind::Remote)], &context);
        assert_eq!(ahead[0].kind, ChipKind::Task);
    }
}
