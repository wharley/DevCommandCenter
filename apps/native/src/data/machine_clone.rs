//! A machine's place in "Nova tarefa" (mockup E1, screen 6): its own
//! projects, and the ones only this computer has, which it clones before
//! the task starts (`POST /api/v1/machines/:id/tasks/clone`). A project is
//! the same on both sides when its remote is: `git@github.com:a/b.git` and
//! `https://github.com/a/b` are one.

use dcc_core::domain::agent_conversation::home_agent_id;
use dcc_core::domain::repository::Repository;
use serde_json::{Value, json};

use super::desktop_api::{ApiError, CreatedTask, DesktopApi, encode};
use super::tasks::Project;

/// A project only this computer has, with the remote the machine clones.
#[derive(Clone, Debug, PartialEq)]
pub struct Clonable {
    pub project: Project,
    pub url: String,
}

impl Clonable {
    /// Its folder under `~/projetos` on the machine.
    pub fn folder(&self) -> String {
        let key = repo_key(&self.url);
        let leaf = key.rsplit('/').next().unwrap_or_default();
        let plain: String = leaf
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let plain = plain.trim_start_matches('.').to_string();
        if plain.is_empty() {
            "projeto".into()
        } else {
            plain
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MachinePlace {
    pub projects: Vec<Project>,
    pub clonable: Vec<Clonable>,
}

/// One remote, however it is written: host and path, lowercase.
pub fn repo_key(url: &str) -> String {
    let mut rest = url.trim().to_ascii_lowercase();
    for scheme in ["https://", "http://", "ssh://", "git://"] {
        if let Some(stripped) = rest.strip_prefix(scheme) {
            rest = stripped.to_string();
            break;
        }
    }
    // `user@host:path` (scp style) and `user@host/path`.
    if let Some((_, after)) = rest.split_once('@') {
        rest = after.to_string();
    }
    if let Some((host, path)) = rest.split_once(':')
        && !host.contains('/')
        // `host:2222/path` is a port, not scp's `host:path`.
        && !path
            .split('/')
            .next()
            .is_some_and(|port| !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()))
    {
        rest = format!("{host}/{path}");
    }
    let rest = rest.trim_end_matches('/');
    rest.strip_suffix(".git").unwrap_or(rest).to_string()
}

/// A computer's own projects, off its task list: the phone's catalog has
/// them too, but asks every agent's CLI first (seconds).
fn repositories(api: &DesktopApi) -> Result<Vec<Repository>, ApiError> {
    let mut list = api.get("/api/v1/task-list")?;
    let mut repositories: Vec<Repository> = serde_json::from_value(
        list.get_mut("repositories")
            .map(Value::take)
            .unwrap_or(Value::Array(Vec::new())),
    )
    .map_err(|error| ApiError::Failed(error.to_string()))?;
    // The agents' own conversations (their homes) are not projects.
    repositories.retain(|repository| home_agent_id(&repository.project_id.0).is_none());
    Ok(repositories)
}

/// The local projects the machine lacks, by remote; one each.
pub fn clonable(local: &[Repository], machine: &[Repository]) -> Vec<Clonable> {
    let there: Vec<String> = machine
        .iter()
        .filter_map(|repository| repository.remote_url.as_deref())
        .map(repo_key)
        .collect();
    let mut seen: Vec<String> = Vec::new();
    local
        .iter()
        .filter_map(|repository| {
            let url = repository.remote_url.clone()?;
            let key = repo_key(&url);
            if key.is_empty() || there.contains(&key) || seen.contains(&key) {
                return None;
            }
            seen.push(key);
            Some(Clonable {
                project: Project::from_repository(repository),
                url,
            })
        })
        .collect()
}

impl DesktopApi {
    /// The machine's projects, and this computer's that it could clone.
    pub fn machine_place(&self, id: &str) -> Result<MachinePlace, ApiError> {
        let there = repositories(&self.on_machine(id))?;
        // This computer's list only adds the "clonar" rows.
        let here = repositories(self).unwrap_or_default();
        Ok(MachinePlace {
            projects: there.iter().map(Project::from_repository).collect(),
            clonable: clonable(&here, &there),
        })
    }

    /// Clones `project` on the machine and starts a task there, in this
    /// app's list when this answers.
    pub fn clone_on_machine(&self, id: &str, project: &Clonable) -> Result<CreatedTask, ApiError> {
        let value = self.request_waiting(
            "POST",
            &format!("/api/v1/machines/{}/tasks/clone", encode(id)),
            Some(&json!({
                "projectId": project.project.project_id,
                "repositoryUrl": project.url,
                "baseBranch": project.project.base_branch,
                "folder": project.folder(),
            })),
            // A first clone of a big repository takes a while.
            std::time::Duration::from_secs(600),
        )?;
        super::machine_lists::read_now(id);
        serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_remote_however_it_is_written() {
        let key = "github.com/wharley/dcc";
        for url in [
            "git@github.com:wharley/dcc.git",
            "https://github.com/wharley/dcc",
            "https://github.com/Wharley/DCC.git/",
            "ssh://git@github.com/wharley/dcc.git",
        ] {
            assert_eq!(repo_key(url), key, "{url}");
        }
        assert_eq!(repo_key("ssh://git@host:2222/a/b.git"), "host:2222/a/b");
    }

    fn repo(id: &str, url: Option<&str>) -> Repository {
        serde_json::from_value(json!({
            "id": id, "projectId": format!("p-{id}"), "name": id, "displayName": null,
            "icon": null, "color": null, "logo": null, "pinnedAt": null,
            "rootPath": format!("/code/{id}"), "baseBranch": "main", "remote": null,
            "remoteUrl": url, "forgeProvider": null, "forgeLogin": null,
            "createdAt": "2026-11-01", "updatedAt": "2026-11-01"
        }))
        .unwrap()
    }

    #[test]
    fn only_what_the_machine_lacks_is_offered_to_clone() {
        let here = [
            repo("app", Some("git@github.com:a/app.git")),
            repo("crm", Some("https://github.com/a/crm-lme.interface")),
            repo("crm-2", Some("https://github.com/a/crm-lme.interface.git")),
            repo("local", None),
        ];
        let there = [repo("app", Some("https://github.com/a/app"))];
        let offered = clonable(&here, &there);
        assert_eq!(offered.len(), 1);
        assert_eq!(offered[0].project.project_id, "p-crm");
        assert_eq!(offered[0].folder(), "crm-lme.interface");
    }

    #[test]
    fn a_machines_place_lists_projects_without_asking_the_agents() {
        let list = |repositories: &[Repository]| {
            (200, json!({ "repositories": repositories }).to_string())
        };
        let mut home = repo("home", Some("https://github.com/a/home"));
        home.project_id.0 = dcc_core::domain::agent_conversation::home_project_id("reviewer");
        let (port, server) = crate::test_support::fake_desktop_answers(vec![
            list(&[repo("app", Some("https://github.com/a/app")), home.clone()]),
            list(&[repo("crm", Some("https://github.com/a/crm")), home]),
        ]);
        let place = DesktopApi::new(port, "k").machine_place("m-1").unwrap();
        let names = |projects: Vec<&Project>| -> Vec<String> {
            projects
                .iter()
                .map(|project| project.name.clone())
                .collect()
        };
        assert_eq!(names(place.projects.iter().collect()), ["app"]);
        assert_eq!(
            names(place.clonable.iter().map(|row| &row.project).collect()),
            ["crm"]
        );
        let asked: Vec<String> = server
            .join()
            .unwrap()
            .into_iter()
            .map(|(line, _)| line)
            .collect();
        assert_eq!(
            asked,
            [
                "GET /api/v1/machines/m-1/proxy/api/v1/task-list",
                "GET /api/v1/task-list"
            ]
        );
    }
}
