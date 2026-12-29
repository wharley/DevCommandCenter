//! Where the Skills page can read and write: the projects, and each one's
//! open tasks with the folder a change lands in. A task of several projects
//! is a place in each.

use super::task_place::TaskPlace;
use super::tasks::{Project, TaskSummary};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillProject {
    pub root: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillTask {
    /// The task that authorises the writes there (a member's own).
    pub id: String,
    /// The task on screen it belongs to.
    pub task: String,
    pub name: String,
    pub project: String,
    pub checkout: String,
    /// The machine that has it, by name; none for this Mac.
    pub machine: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SkillPlaces {
    pub projects: Vec<SkillProject>,
    /// Newest first, as the task list.
    pub tasks: Vec<SkillTask>,
}

impl SkillPlaces {
    /// `project_of`: the project a task's folder shows as (a machine's
    /// folder, as this Mac's project of the same remote).
    pub fn new(
        projects: &[Project],
        tasks: &[TaskSummary],
        project_of: impl Fn(&str) -> Option<Project>,
    ) -> Self {
        let mut places = Self::default();
        for project in projects.iter().filter(|project| !project.missing) {
            places.add_project(&project.root_path, &project.display_name);
        }
        for task in tasks.iter().filter(|task| task.status.is_selectable()) {
            let own = (&task.id, &task.root_path, task.worktree_path.as_ref());
            let checkouts: Vec<_> = if task.members.is_empty() {
                vec![own]
            } else {
                task.members
                    .iter()
                    .map(|member| (&member.id, &member.root_path, member.worktree_path.as_ref()))
                    .collect()
            };
            for (id, root, worktree) in checkouts {
                if root.trim().is_empty() {
                    continue;
                }
                let project = match project_of(root) {
                    Some(project) => {
                        places.add_project(&project.root_path, &project.display_name);
                        project.root_path
                    }
                    None => {
                        let folder = root.trim_end_matches('/').rsplit('/').next();
                        places.add_project(root, folder.unwrap_or(root));
                        root.clone()
                    }
                };
                places.tasks.push(SkillTask {
                    id: id.clone(),
                    task: task.id.clone(),
                    name: task.name.clone(),
                    project,
                    checkout: worktree
                        .map(|path| path.trim())
                        .filter(|path| !path.is_empty())
                        .unwrap_or(root.trim())
                        .to_string(),
                    machine: TaskPlace::machine_of(root)
                        .map(|machine| super::machine_places::of_machine(&machine).name),
                });
            }
        }
        places
    }

    fn add_project(&mut self, root: &str, name: &str) {
        if !self.projects.iter().any(|project| project.root == root) {
            self.projects.push(SkillProject {
                root: root.into(),
                name: name.into(),
            });
        }
    }

    pub fn of_project<'a>(&'a self, root: &'a str) -> impl Iterator<Item = &'a SkillTask> {
        self.tasks.iter().filter(move |task| task.project == root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::tasks::{TaskMember, TaskStatus};

    #[test]
    fn a_task_is_a_place_in_each_of_its_projects() {
        let mut one = TaskSummary::test("t-1");
        one.worktree_path = Some("/wt/one".into());
        let mut both = TaskSummary::test("t-2");
        both.members = ["app", "site"]
            .map(|name| TaskMember {
                id: format!("t-2-{name}"),
                project_name: name.into(),
                root_path: format!("/{name}"),
                worktree_path: None,
                branch: "main".into(),
            })
            .to_vec();
        let mut done = TaskSummary::test("t-3");
        done.status = TaskStatus::Archived;
        let places = SkillPlaces::new(&[], &[one, both, done], |_| None);
        let names: Vec<&str> = places
            .projects
            .iter()
            .map(|project| project.name.as_str())
            .collect();
        assert_eq!(names, ["repo", "app", "site"]);
        let first = places.of_project("/repo").next().unwrap();
        assert_eq!(first.checkout, "/wt/one", "the worktree, not the project");
        let member = places.of_project("/site").next().unwrap();
        assert_eq!(
            (member.id.as_str(), member.task.as_str()),
            ("t-2-site", "t-2")
        );
        assert_eq!(places.tasks.len(), 3, "an archived task takes no writes");
    }
}
