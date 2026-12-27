//! Every computer's projects by the repository they are of: the same one is
//! often a project of this computer and of a machine.

use dcc_core::domain::agent_conversation::home_agent_id;
use dcc_core::domain::repository::github_slug;
use dcc_server::task_list::TaskList;

use super::machines::machine_of_path;
use super::tasks::repository_display_name;

/// A project of a computer that is on GitHub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepositoryPlace {
    /// None: this computer.
    pub machine: Option<String>,
    /// The project's id on that computer.
    pub project_id: String,
    /// `owner/name`, lowercased.
    pub repository: String,
    pub name: String,
}

/// Each computer's, the machines' folders already marked; the agents' homes
/// excluded.
pub fn of_lists(lists: &[TaskList]) -> Vec<RepositoryPlace> {
    lists
        .iter()
        .flat_map(|list| list.repositories.iter())
        .filter(|repository| home_agent_id(&repository.project_id.0).is_none())
        .filter_map(|repository| {
            Some(RepositoryPlace {
                machine: machine_of_path(&repository.root_path),
                project_id: repository.project_id.0.clone(),
                repository: github_slug(repository.remote_url.as_deref()?)?,
                name: repository_display_name(repository),
            })
        })
        .collect()
}
