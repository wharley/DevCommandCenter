//! What the code column reads of a task's checkout, where the task lives: a
//! task of this Mac from its disk, as it always was; a task of a machine
//! from that machine's server (`dcc_server::http_api::git_checkout`), which
//! runs the same readers on its own disk. The column never picks which.

use std::path::PathBuf;

use base64::Engine;
use dcc_core::domain::workspace_git::{
    WorkspaceGitBranchDiffOutput, WorkspaceGitPreviewScope, WorkspaceGitStatusOutput,
};
use dcc_infra::task_checkout::{self, CheckoutDelivery, CheckoutFiles};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::desktop_api::{ApiError, DesktopApi};
use super::task_place::TaskPlace;

/// A change's two versions and whether it reads as one column.
pub type Versions = (Vec<u8>, Vec<u8>, bool);

#[derive(Clone)]
pub enum CheckoutReads {
    Here { root: String, db_path: PathBuf },
    Machine { root: String, api: DesktopApi },
}

#[derive(Deserialize)]
struct EncodedVersions {
    original: String,
    modified: String,
    inline: bool,
}

fn bytes(encoded: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|error| error.to_string())
}

/// The machine's refusal in words; one whose DCC does not know the route
/// yet says to update it there.
fn said(error: ApiError) -> String {
    match error {
        ApiError::Failed(message) if message == "HTTP 404" => {
            "O DCC da máquina ainda não deixa ler isso daqui. Atualize o DCC lá.".into()
        }
        ApiError::Failed(message) if !message.trim().is_empty() => message,
        other => other.to_string(),
    }
}

fn ask<T: DeserializeOwned>(api: &DesktopApi, read: &str, body: &Value) -> Result<T, String> {
    let answer = api
        .post(&format!("/api/v1/git/checkout/{read}"), body)
        .map_err(said)?;
    serde_json::from_value(answer).map_err(|error| error.to_string())
}

impl CheckoutReads {
    /// `endpoint` is this Mac's API; none while it is closed.
    pub fn of(
        place: &TaskPlace,
        endpoint: Option<DesktopApi>,
        db_path: PathBuf,
    ) -> Result<Self, ApiError> {
        let root = place.root.clone();
        Ok(match &place.machine {
            None => Self::Here { root, db_path },
            Some(machine) => Self::Machine {
                root,
                api: endpoint.ok_or(ApiError::DesktopClosed)?.on_machine(machine),
            },
        })
    }

    /// The same, through this Mac's own API.
    pub fn at(place: &TaskPlace, db_path: PathBuf) -> Result<Self, String> {
        let root = place.root.clone();
        if place.is_local() {
            return Ok(Self::Here { root, db_path });
        }
        let api = place
            .machine_api()
            .ok_or("DCC não está respondendo neste Mac.")?;
        Ok(Self::Machine { root, api })
    }

    pub fn status(&self) -> Result<WorkspaceGitStatusOutput, String> {
        match self {
            Self::Here { root, .. } => dcc_infra::workspace_git::read_workspace_git_status(root),
            Self::Machine { root, api } => ask(api, "status", &json!({ "workspaceRoot": root })),
        }
    }

    pub fn files(&self) -> Result<CheckoutFiles, String> {
        match self {
            Self::Here { root, .. } => task_checkout::files(root),
            Self::Machine { root, api } => ask(api, "files", &json!({ "workspaceRoot": root })),
        }
    }

    pub async fn branch_diff(&self) -> Result<WorkspaceGitBranchDiffOutput, String> {
        match self {
            Self::Here { root, db_path } => {
                dcc_infra::workspace_git::workspace_git_branch_diff(db_path, root).await
            }
            Self::Machine { root, api } => {
                ask(api, "branch-diff", &json!({ "workspaceRoot": root }))
            }
        }
    }

    /// The task with its pull request and rules. Straight on the background
    /// executor: the forge's context blocks on its own futures inside.
    pub async fn delivery(&self, branch: Option<String>) -> Result<CheckoutDelivery, String> {
        match self {
            Self::Here { root, db_path } => {
                Ok(task_checkout::delivery(db_path, root, branch).await)
            }
            Self::Machine { root, api } => ask(
                api,
                "delivery",
                &json!({ "workspaceRoot": root, "branch": branch }),
            ),
        }
    }

    pub fn versions(
        &self,
        path: &str,
        status: &str,
        scope: &WorkspaceGitPreviewScope,
        base: Option<&str>,
    ) -> Result<Versions, String> {
        match self {
            Self::Here { root, .. } => dcc_infra::workspace_file_preview::file_preview_bytes(
                root, path, status, scope, base,
            ),
            Self::Machine { root, api } => {
                let read: EncodedVersions = ask(
                    api,
                    "preview",
                    &json!({
                        "workspaceRoot": root,
                        "path": path,
                        "status": status,
                        "scope": scope,
                        "base": base,
                    }),
                )?;
                Ok((bytes(&read.original)?, bytes(&read.modified)?, read.inline))
            }
        }
    }

    /// The projects of a task with more than one (task id, name).
    pub async fn projects(&self, task: &str) -> Vec<(String, String)> {
        match self {
            Self::Here { db_path, .. } => task_checkout::projects(db_path, task).await,
            Self::Machine { api, .. } => {
                ask(api, "projects", &json!({ "workspaceId": task })).unwrap_or_default()
            }
        }
    }
}
