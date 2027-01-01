//! Reads everything the sidebar shows from the database the desktop app
//! writes, through the same `dcc-infra` repositories. Blocking: call it off
//! the UI thread.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use dcc_core::domain::delegation::DelegationStatus;
use dcc_core::ports::RepositoryRepo;
use dcc_infra::db::{SqliteSessionRepo, SqliteWorkspaceRepo};
use futures::executor::block_on;

use dcc_core::domain::agent_conversation::home_agent_id;
use dcc_core::domain::no_project::is_persons_project;

use super::activity::{TaskActivity, provider_id, task_activity};
use super::agent_place::on_machine;
use super::agents::AgentRecord;
use super::machine_lists::Reach;
use super::machine_team::MachineTeam;
use super::repository_places::RepositoryPlace;
use super::task_place::TaskPlace;
use super::tasks::{Project, TaskSummary, fold_bundles};

/// Same folder as the desktop: `DCC_APP_DATA_DIR`, else the app's data dir
/// (`com.devcommandcenter.app`, `.dev` in debug builds like `yarn dev`).
pub fn database_path() -> PathBuf {
    if let Some(dir) = std::env::var_os("DCC_APP_DATA_DIR") {
        return PathBuf::from(dir).join("database.sqlite");
    }
    let identifier = if cfg!(debug_assertions) {
        "com.devcommandcenter.app.dev"
    } else {
        "com.devcommandcenter.app"
    };
    dirs::data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(identifier)
        .join("database.sqlite")
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SidebarData {
    /// Tasks as the rail lists them, newest update first; idea tasks excluded.
    pub tasks: Vec<TaskSummary>,
    /// Projects, the agents' homes excluded.
    pub projects: Vec<Project>,
    /// The project a machine's task shows, by the machine's folder: this
    /// Mac's project of the same remote, else the machine's own. Not in
    /// `projects`: no task of this Mac starts there.
    pub machine_projects: HashMap<String, Project>,
    /// Each machine project as the machine has it (its own folder there),
    /// with its machine, by the folder marked with the machine: where a
    /// task of it starts ("Nova tarefa daqui" on a commit there).
    pub machine_origins: HashMap<String, (String, Project)>,
    pub activities: HashMap<String, TaskActivity>,
    pub provider_ids: HashMap<String, String>,
    /// Notes still open, across projects (the rail's Notes count).
    pub open_notes: usize,
    /// Delegated edits waiting for the person to apply or discard, by task.
    pub review_pending: HashMap<String, usize>,
    /// Resident agents with their sessions' state.
    pub agents: Vec<super::agents::AgentRecord>,
    /// The agents that live on each paired machine, by the machine's id.
    pub machine_teams: Vec<super::machine_team::MachineTeam>,
    /// Each agent's own conversation task (its home), by agent id (a
    /// machine's marked with it); not in
    /// `tasks` nor `projects`.
    pub agent_homes: HashMap<String, String>,
    /// Tasks an agent proposed or started, by the task they hang under.
    pub child_tasks: HashMap<String, Vec<super::child_tasks::ChildTask>>,
    /// The folders each project links, by repository id, and which of them
    /// have no Git (they ride along as context).
    pub linked_folders: HashMap<String, dcc_core::application::linked_task::LinkedFolders>,
    /// Pull requests an agent asked to review that the app has not taken.
    pub review_requests: Vec<dcc_core::domain::pr_review_request::PrReviewRequest>,
    /// The agent each task belongs to (`task_agents`), by task id.
    pub task_agents: HashMap<String, String>,
    /// The tasks agents opened, with the conversation each came from.
    pub opened_tasks: HashMap<String, super::task_agents::OpenedTask>,
    /// What the team room's report shows of each task, by delegation id.
    pub task_reports: HashMap<String, super::task_reports::TaskReport>,
    /// Agents an agent proposed that the person has not answered.
    pub agent_proposals: Vec<dcc_core::domain::agent_proposal::AgentProposal>,
    /// Changes an agent proposed to what exists, not answered yet.
    pub agent_changes: Vec<dcc_core::domain::agent_change::AgentChange>,
    /// The issue each task started from, by task id ("Issue #142").
    pub issue_numbers: HashMap<String, u32>,
    /// Every computer's projects that are on GitHub.
    pub repository_places: Vec<RepositoryPlace>,
}

/// One row per project, by name (`listRepositories` folded by
/// `projectId`): for the connectors switched off per project.
pub fn project_names(db_path: &Path) -> Vec<(String, String)> {
    let Ok(workspaces) = (db_path.exists())
        .then(|| SqliteWorkspaceRepo::open(db_path))
        .transpose()
    else {
        return Vec::new();
    };
    let Some(workspaces) = workspaces else {
        return Vec::new();
    };
    let mut projects: Vec<(String, String)> = Vec::new();
    for repository in block_on(workspaces.list_repositories()).unwrap_or_default() {
        if !is_persons_project(&repository.project_id.0) {
            continue;
        }
        if !projects
            .iter()
            .any(|(id, _)| *id == repository.project_id.0)
        {
            let name = repository
                .display_name
                .clone()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| repository.name.clone());
            projects.push((repository.project_id.0.clone(), name));
        }
    }
    projects.sort_by_key(|(_, name)| name.to_lowercase());
    projects
}

pub fn load(db_path: &Path, untitled: &str) -> anyhow::Result<SidebarData> {
    if !db_path.exists() {
        return Ok(SidebarData::default());
    }
    let sessions = SqliteSessionRepo::open_read_only(db_path)?;
    // This Mac's tasks, then each paired machine's as it last listed them.
    let here = dcc_server::task_list::read(db_path).map_err(anyhow::Error::msg)?;
    let mut lists = vec![here];
    let mut machine_teams = Vec::new();
    for machine in super::machine_lists::current() {
        let mut list = machine.list;
        mark(&mut list, &machine.machine);
        machine_teams.push(MachineTeam {
            machine: machine.machine,
            name: machine.name,
            reach: machine.reach,
            // While it answers it is as of now: a time that moves on each
            // read would redraw the app for nothing.
            read_at: machine.read_at.filter(|_| machine.reach != Reach::Online),
            ..MachineTeam::default()
        });
        lists.push(list);
    }

    let projects: Vec<Project> = lists[0]
        .repositories
        .iter()
        .filter(|repository| is_persons_project(&repository.project_id.0))
        .map(|repository| Project {
            missing: !std::path::Path::new(&repository.root_path).is_dir(),
            ..Project::from_repository(repository)
        })
        .collect();
    let machine_projects = machine_projects(&lists, &projects);
    let machine_origins = machine_origins(&lists);
    let repository_places = super::repository_places::of_lists(&lists);
    let mut tasks: Vec<TaskSummary> = Vec::new();
    for list in &mut lists {
        for workspace in &list.workspaces {
            let folders = list
                .context_folders
                .remove(&workspace.id.0)
                .unwrap_or_default();
            tasks.push(TaskSummary::from_workspace(workspace, folders, untitled));
        }
    }
    // As each database orders them: newest update first.
    tasks.sort_by(|left, right| {
        (&right.updated_at, &right.created_at).cmp(&(&left.updated_at, &left.created_at))
    });
    remember_machines(&lists, &machine_projects, &projects);
    let agent_homes: HashMap<String, String> = tasks
        .iter()
        .filter(|task| task.status.is_selectable())
        .filter_map(|task| {
            let agent = home_agent_id(&task.project_id)?;
            let agent = match TaskPlace::machine_of(&task.root_path) {
                Some(machine) => on_machine(&machine, agent),
                None => agent.to_string(),
            };
            Some((agent, task.id.clone()))
        })
        .collect();
    let bundles: Vec<_> = lists.iter().flat_map(|list| list.bundles.clone()).collect();
    let tasks: Vec<TaskSummary> = fold_bundles(tasks, &bundles, &projects)
        .into_iter()
        .filter(|task| home_agent_id(&task.project_id).is_none())
        .collect();

    let delegations: Vec<_> = lists
        .iter()
        .flat_map(|list| list.delegations.clone())
        .collect();
    // A task an agent opened in a project is that task's own conversation.
    let delegated: HashSet<String> = delegations
        .iter()
        .filter(|delegation| delegation.budget.new_task.is_none())
        .filter_map(|delegation| delegation.child_session_id.as_ref().map(|id| id.0.clone()))
        .collect();
    let child_tasks = super::child_tasks::by_workspace(&delegations);
    let mut review_pending: HashMap<String, usize> = HashMap::new();
    for delegation in &delegations {
        if delegation.status == DelegationStatus::ReviewPending {
            *review_pending
                .entry(delegation.workspace_id.0.clone())
                .or_default() += 1;
        }
    }
    let mut activities = HashMap::new();
    let mut provider_ids = HashMap::new();
    let summaries_of: HashMap<&str, &Vec<_>> = lists
        .iter()
        .flat_map(|list| list.sessions.iter())
        .map(|(task, summaries)| (task.as_str(), summaries))
        .collect();
    for task in &tasks {
        let summaries = summaries_of
            .get(task.id.as_str())
            .map(|summaries| summaries.as_slice())
            .unwrap_or_default();
        if let Some(provider) = provider_id(summaries, &delegated) {
            provider_ids.insert(task.id.clone(), provider);
        }
        // Like the desktop, only open tasks are followed live.
        if !task.status.is_selectable() {
            continue;
        }
        if let Some(activity) = task_activity(summaries) {
            activities.insert(task.id.clone(), activity);
        }
    }

    let open_notes = sessions
        .list_project_notes()
        .map_err(anyhow::Error::msg)?
        .iter()
        .filter(|note| note.status == "open")
        .count();

    let agents = super::agents::load(&sessions, &lists[1..])?;
    for (team, list) in machine_teams.iter_mut().zip(&lists[1..]) {
        team.fill(list, &machine_projects);
    }
    // Whose each task is, whichever computer its agent lives on.
    let everyone: Vec<AgentRecord> = agents
        .iter()
        .chain(
            machine_teams
                .iter()
                .flat_map(|team| team.agents.iter().flatten()),
        )
        .cloned()
        .collect();
    let task_agents = super::task_agents::by_task(&everyone, &delegations);
    let opened_tasks = super::task_agents::opened_tasks(&everyone, &delegations);
    let task_reports = super::task_reports::by_delegation(&delegations, &everyone);
    // A small table, empty but for a moment after an agent asks.
    let review_requests = sessions.waiting_pr_review_requests().unwrap_or_default();
    let agent_proposals = sessions.waiting_agent_proposals().unwrap_or_default();
    let agent_changes = sessions.waiting_agent_changes().unwrap_or_default();
    let issue_numbers: HashMap<String, u32> = lists
        .iter()
        .flat_map(|list| list.issues.iter())
        .map(|issue| (issue.workspace_id.clone(), issue.link.number))
        .collect();

    let linked_folders = std::mem::take(&mut lists[0].linked_folders)
        .into_iter()
        .filter(|(_, paths)| !paths.is_empty())
        .map(|(id, paths)| {
            let linked = dcc_core::application::linked_task::LinkedFolders {
                context_paths: dcc_infra::project_actions::linked_context_paths(&paths),
                paths,
            };
            (id, linked)
        })
        .collect();
    Ok(SidebarData {
        linked_folders,
        tasks,
        projects,
        machine_projects,
        machine_origins,
        activities,
        provider_ids,
        open_notes,
        review_pending,
        agents,
        machine_teams,
        agent_homes,
        child_tasks,
        review_requests,
        agent_proposals,
        agent_changes,
        task_agents,
        opened_tasks,
        task_reports,
        issue_numbers,
        repository_places,
    })
}

/// Whose each machine's task and conversation is, for every later call
/// about it (`TaskPlace`).
fn remember_machines(
    lists: &[dcc_server::task_list::TaskList],
    machine_projects: &HashMap<String, Project>,
    projects: &[Project],
) {
    use super::task_place::{MachineTask, Machines};
    let mut machines = Machines::default();
    for list in &lists[1..] {
        for workspace in &list.workspaces {
            let Some(machine) = TaskPlace::machine_of(&workspace.root_path) else {
                continue;
            };
            let project_here = machine_projects
                .get(&workspace.root_path)
                .filter(|project| projects.iter().any(|here| here.id == project.id))
                .map(|project| project.project_id.clone());
            for summary in list.sessions.get(&workspace.id.0).into_iter().flatten() {
                machines
                    .sessions
                    .insert(summary.session.id.0.clone(), machine.clone());
            }
            machines.tasks.insert(
                workspace.id.0.clone(),
                MachineTask {
                    machine,
                    project_here,
                },
            );
        }
    }
    TaskPlace::remember_machines(machines);
}

/// Each machine project's look, by its folder: a project cloned on this
/// Mac too (the same remote) is shown as here, with its glyph and name, as
/// T3 groups projects by their repository.
fn machine_projects(
    lists: &[dcc_server::task_list::TaskList],
    projects: &[Project],
) -> HashMap<String, Project> {
    use dcc_core::domain::repository::remote_key;
    let key = |repository: &dcc_core::domain::repository::Repository| {
        repository.remote_url.as_deref().and_then(remote_key)
    };
    let here: HashMap<String, &Project> = lists[0]
        .repositories
        .iter()
        .filter_map(|repository| {
            let project = projects
                .iter()
                .find(|project| project.id == repository.id.0)?;
            Some((key(repository)?, project))
        })
        .collect();
    lists[1..]
        .iter()
        .flat_map(|list| list.repositories.iter())
        .map(|repository| {
            let project = key(repository)
                .and_then(|key| here.get(&key))
                .map(|project| (*project).clone())
                .unwrap_or_else(|| Project::from_repository(repository));
            (repository.root_path.clone(), project)
        })
        .collect()
}

fn machine_origins(
    lists: &[dcc_server::task_list::TaskList],
) -> HashMap<String, (String, Project)> {
    lists[1..]
        .iter()
        .flat_map(|list| list.repositories.iter())
        .filter_map(|repository| {
            let machine = super::machines::machine_of_path(&repository.root_path)?;
            let there = super::machines::remote_path(&repository.root_path)?;
            let project = Project {
                root_path: there,
                ..Project::from_repository(repository)
            };
            Some((repository.root_path.clone(), (machine, project)))
        })
        .collect()
}

/// A machine's list with its folders marked with the machine: how the app
/// tells, in memory, whose a folder is (`TaskPlace::of`).
fn mark(list: &mut dcc_server::task_list::TaskList, machine: &str) {
    let here = |path: &mut String| *path = super::machines::machine_path(machine, path);
    for workspace in &mut list.workspaces {
        here(&mut workspace.root_path);
        if let Some(worktree) = workspace.worktree_path.as_mut() {
            here(worktree);
        }
    }
    for repository in &mut list.repositories {
        here(&mut repository.root_path);
    }
    for summary in list.sessions.values_mut().flatten() {
        if let Some(folder) = summary.session.working_directory_override.as_mut() {
            here(folder);
        }
    }
    for folders in list.context_folders.values_mut() {
        folders.iter_mut().for_each(here);
    }
}

#[cfg(test)]
#[path = "loader_tests.rs"]
mod tests;
