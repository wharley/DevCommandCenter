//! "Remover projeto", on the computer that has the project: this Mac or a
//! paired machine. Asked first whether it can go, which changes nothing;
//! then its tasks' terminals end, so nothing writes in the folders while
//! they are deleted; then it goes. Blocking: run off the UI thread.

use std::path::Path;
use std::time::Duration;

use dcc_core::domain::repository::RepositoryId;
use dcc_core::domain::workspace::WorkspaceId;
use dcc_infra::workspace_deletion::DeletionRuntime;
use dcc_infra::workspace_deletion::project::{self, PROJECT_BUSY, PROJECT_IN_OTHER_TASKS};
use futures::executor::block_on;

use super::deletion::{DeleteError, classify, exclusive};
use super::desktop_api::{ApiError, DesktopApi};

/// Why a project was not removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoveError {
    /// An agent is working in one of its tasks.
    Busy,
    /// Tasks of another project work in this one too: their names.
    InOtherTasks(Vec<String>),
    /// The machine did not answer; nothing was removed.
    MachineAway,
    /// It stopped answering with the removal already asked.
    MachineLost,
    /// Its DCC has no removal for another computer yet.
    MachineOld,
    Delete(DeleteError),
}

fn refusal(message: String) -> RemoveError {
    if message == PROJECT_BUSY {
        return RemoveError::Busy;
    }
    if let Some(names) = message.strip_prefix(PROJECT_IN_OTHER_TASKS) {
        return RemoveError::InOtherTasks(serde_json::from_str(names).unwrap_or_default());
    }
    RemoveError::Delete(classify(message))
}

/// Removes `repository_id` with its tasks from `machine`, or from this Mac;
/// its folder on disk stays, unless it is a consultation's.
pub fn remove_project(
    db_path: &Path,
    machine: Option<&str>,
    repository_id: &str,
) -> Result<(), RemoveError> {
    if let Some(machine) = machine {
        let api = DesktopApi::load()
            .ok_or(RemoveError::MachineAway)?
            .on_machine(machine);
        remove_on(&api, repository_id)?;
        super::machine_lists::read_now(machine);
        return Ok(());
    }
    let id = RepositoryId(repository_id.to_string());
    if let Some(host) = super::host::current() {
        super::host::block_on(remove_here(&host.workspace, &id))
            .unwrap_or_else(|| Err("the backend is not running".into()))
            .map_err(refusal)?;
        super::deletion::let_go_of_attachments(db_path);
        return Ok(());
    }
    exclusive(db_path, |runtime| block_on(remove_here(runtime, &id))).map_err(|error| match error {
        DeleteError::Failed(message) => refusal(message),
        error => RemoveError::Delete(error),
    })
}

async fn remove_here<R: DeletionRuntime>(runtime: &R, id: &RepositoryId) -> Result<(), String> {
    let tasks = project::project_tasks(runtime, id).await?;
    if let Some(api) = DesktopApi::load() {
        end_terminals(&api, tasks);
    }
    project::remove_project(runtime, id).await
}

fn end_terminals(api: &DesktopApi, tasks: Vec<WorkspaceId>) {
    if tasks.is_empty() {
        return;
    }
    let ids: Vec<String> = tasks.into_iter().map(|id| id.0).collect();
    if let Err(error) = api.end_task_terminals(&ids) {
        eprintln!("[dcc-native] ending the project's terminals: {error}");
    }
}

/// The same on a machine, through its API.
fn remove_on(api: &DesktopApi, repository_id: &str) -> Result<(), RemoveError> {
    let ask = |check: bool| {
        api.request_waiting(
            "POST",
            "/api/v1/repositories/remove",
            Some(&serde_json::json!({ "repositoryId": repository_id, "check": check })),
            Duration::from_secs(if check { 30 } else { 180 }),
        )
    };
    let answer = ask(true).map_err(|error| machine_error(error, RemoveError::MachineAway))?;
    let tasks = answer
        .get("taskIds")
        .cloned()
        .and_then(|ids| serde_json::from_value(ids).ok())
        .unwrap_or_default();
    end_terminals(api, tasks);
    ask(false)
        .map(drop)
        .map_err(|error| machine_error(error, RemoveError::MachineLost))
}

fn machine_error(error: ApiError, silent: RemoveError) -> RemoveError {
    match error {
        ApiError::Refused { message, .. } => refusal(message),
        ApiError::Failed(message) if message == "HTTP 404" => RemoveError::MachineOld,
        ApiError::DesktopClosed | ApiError::TimedOut => silent,
        error => RemoveError::Delete(DeleteError::Failed(error.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::fake_desktop_answers;

    #[test]
    fn a_machines_project_is_checked_then_removed_there() {
        let (port, server) = fake_desktop_answers(vec![
            (200, r#"{"taskIds":[]}"#.into()),
            (200, r#"{"removed":true}"#.into()),
        ]);
        assert_eq!(remove_on(&DesktopApi::new(port, "k"), "/srv/app"), Ok(()));
        let asked = server.join().unwrap();
        for ((line, body), check) in asked.iter().zip([true, false]) {
            assert_eq!(line, "POST /api/v1/repositories/remove");
            let body: serde_json::Value = serde_json::from_str(body).unwrap();
            assert_eq!(
                body,
                serde_json::json!({ "repositoryId": "/srv/app", "check": check })
            );
        }
        assert_eq!(asked.len(), 2);
    }

    #[test]
    fn a_refusal_removes_nothing_and_says_why() {
        let refused = |message: &str| ApiError::Refused {
            code: "remove_refused".into(),
            message: message.into(),
            target: None,
            report: None,
        };
        let away = || RemoveError::MachineAway;
        assert_eq!(
            machine_error(refused("project_busy"), away()),
            RemoveError::Busy
        );
        assert_eq!(
            machine_error(refused(r#"project_in_other_tasks: ["Loja"]"#), away()),
            RemoveError::InOtherTasks(vec!["Loja".into()])
        );
        assert_eq!(
            machine_error(ApiError::Failed("HTTP 404".into()), away()),
            RemoveError::MachineOld
        );
        assert_eq!(
            machine_error(ApiError::TimedOut, away()),
            RemoveError::MachineAway
        );
    }
}
