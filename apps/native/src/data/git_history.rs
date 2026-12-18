//! B5: the "Histórico" tab, a commit on the stage and the editor's blame,
//! read from the desktop (`/api/v1/git/history/*`), and the actions on a
//! commit.

use dcc_core::domain::git_history::{
    Blame, CommitAction, CommitActionOutcome, CommitDetail, CommitFileTexts, LogPage, LogQuery,
};
use serde_json::{Value, json};

use super::desktop_api::{ApiError, DesktopApi};

fn decode<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, ApiError> {
    serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
}

impl DesktopApi {
    pub fn git_log(&self, root: &str, query: &LogQuery) -> Result<LogPage, ApiError> {
        let mut body = serde_json::to_value(query).map_err(|e| ApiError::Failed(e.to_string()))?;
        body["workspaceRoot"] = json!(root);
        decode(self.post("/api/v1/git/history/log", &body)?)
    }

    /// The commit and its page on the forge (`webUrl`), when it has one.
    pub fn git_commit(
        &self,
        root: &str,
        sha: &str,
    ) -> Result<(CommitDetail, Option<String>), ApiError> {
        let answer = self.post(
            "/api/v1/git/history/commit",
            &json!({ "workspaceRoot": root, "sha": sha }),
        )?;
        let page = answer["webUrl"].as_str().map(str::to_string);
        Ok((decode(answer)?, page))
    }

    pub fn git_commit_file(
        &self,
        root: &str,
        sha: &str,
        path: &str,
        old_path: Option<&str>,
    ) -> Result<CommitFileTexts, ApiError> {
        decode(self.post(
            "/api/v1/git/history/commit-file",
            &json!({ "workspaceRoot": root, "sha": sha, "path": path, "oldPath": old_path }),
        )?)
    }

    /// `contents`: the editor's text; `revision`: blame an older commit.
    pub fn git_blame(
        &self,
        root: &str,
        path: &str,
        contents: Option<&str>,
        revision: Option<&str>,
    ) -> Result<Blame, ApiError> {
        decode(self.post(
            "/api/v1/git/history/blame",
            &json!({
                "workspaceRoot": root,
                "path": path,
                "contents": contents,
                "revision": revision,
            }),
        )?)
    }

    pub fn git_commit_action(
        &self,
        root: &str,
        sha: &str,
        action: CommitAction,
    ) -> Result<CommitActionOutcome, ApiError> {
        decode(self.post(
            "/api/v1/git/history/action",
            &json!({ "workspaceRoot": root, "sha": sha, "action": action }),
        )?)
    }

    pub fn git_abort_commit_action(
        &self,
        root: &str,
        action: CommitAction,
    ) -> Result<(), ApiError> {
        self.post(
            "/api/v1/git/history/abort",
            &json!({ "workspaceRoot": root, "action": action }),
        )
        .map(|_| ())
    }

    /// "Concluir": the resolved cherry-pick or revert makes its commit.
    pub fn git_finish_commit_action(
        &self,
        root: &str,
        action: CommitAction,
    ) -> Result<CommitActionOutcome, ApiError> {
        decode(self.post(
            "/api/v1/git/history/finish",
            &json!({ "workspaceRoot": root, "action": action }),
        )?)
    }

    pub fn git_create_branch(&self, root: &str, name: &str, sha: &str) -> Result<(), ApiError> {
        self.post(
            "/api/v1/git/history/branch",
            &json!({ "workspaceRoot": root, "name": name, "sha": sha }),
        )
        .map(|_| ())
    }

    /// "Nova tarefa daqui": the task just created moves to the commit.
    pub fn git_start_at(&self, workspace_id: &str, sha: &str) -> Result<(), ApiError> {
        self.post(
            "/api/v1/git/history/start-at",
            &json!({ "workspaceId": workspace_id, "sha": sha }),
        )
        .map(|_| ())
    }
}
