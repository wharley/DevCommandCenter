//! What of a project's test accounts and environments this Mac sent to the
//! machines that have the project, and sending it
//! (`crates/dcc-server/src/http_api/test_secrets_carry.rs`). No secret ever
//! passes by here: only names and where each one is.

use std::collections::HashMap;

use dcc_infra::test_accounts::AccountSummary;
use serde::Deserialize;
use serde_json::{Value, json};

use super::desktop_api::{ApiError, DesktopApi};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Copy {
    #[default]
    None,
    Sent,
    /// Changed here after it was sent.
    Changed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyKind {
    Account,
    Environment,
}

impl CopyKind {
    fn wire(self) -> &'static str {
        match self {
            Self::Account => "account",
            Self::Environment => "environment",
        }
    }
}

/// A paired machine that has the project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct MachineCopies {
    pub id: String,
    pub name: String,
    pub online: bool,
    /// Its DCC is older than this: nothing can be sent yet.
    pub old: bool,
    accounts: HashMap<String, Copy>,
    environments: HashMap<String, Copy>,
}

impl MachineCopies {
    pub fn of(&self, kind: CopyKind, name: &str) -> Copy {
        let kept = match kind {
            CopyKind::Account => &self.accounts,
            CopyKind::Environment => &self.environments,
        };
        kept.get(name).copied().unwrap_or_default()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct TestCopies {
    /// The accounts as this Mac keeps them.
    pub accounts: Vec<AccountSummary>,
    pub machines: Vec<MachineCopies>,
}

/// The project, by a task of this Mac or, on a machine's task, by its
/// folder here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectOf {
    Task(String),
    Folder(String),
}

impl ProjectOf {
    fn with(&self, mut rest: Value) -> Value {
        match self {
            Self::Task(id) => rest["workspaceId"] = json!(id),
            Self::Folder(root) => rest["projectRoot"] = json!(root),
        }
        rest
    }
}

impl DesktopApi {
    pub fn test_copies(
        &self,
        project: &ProjectOf,
        accounts: &[String],
        environments: &[String],
    ) -> Result<TestCopies, ApiError> {
        let body = project.with(json!({ "accounts": accounts, "environments": environments }));
        Self::decoded(self.post("/api/v1/testing/machines", &body)?)
    }

    /// "Enviar" and "Atualizar" (`send`), "Remover de lá".
    pub fn copy_to_machine(
        &self,
        project: &ProjectOf,
        machine: &str,
        kind: CopyKind,
        name: &str,
        send: bool,
    ) -> Result<(), ApiError> {
        let body = project.with(json!({
            "act": if send { "send" } else { "remove" },
            "kind": kind.wire(),
            "name": name,
        }));
        self.post(&format!("/api/v1/machines/{machine}/test-secrets"), &body)
            .map(|_| ())
    }

    /// The pictures and the video of a test that ran on a machine, to this
    /// Mac's own folder.
    pub fn bring_test_files(
        &self,
        machine: &str,
        test: &str,
        shots: u32,
        video: bool,
    ) -> Result<(), ApiError> {
        self.request_waiting(
            "POST",
            &format!("/api/v1/machines/{machine}/tests/{test}/files"),
            Some(&json!({ "shots": shots, "video": video })),
            std::time::Duration::from_secs(300),
        )
        .map(|_| ())
    }
}

/// The machines that did not answer when something was deleted here, and
/// may still have it.
pub fn left(answer: &Value) -> Vec<String> {
    answer["left"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|name| name.as_str().map(str::to_string))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_the_machine_said_nothing_of_was_not_sent() {
        let copies: TestCopies = serde_json::from_value(json!({
            "accounts": [],
            "machines": [{
                "id": "m-1", "name": "VPS", "online": true, "old": false,
                "accounts": { "Lojista": "changed" }, "environments": {},
            }],
        }))
        .unwrap();
        let machine = &copies.machines[0];
        assert_eq!(machine.of(CopyKind::Account, "Lojista"), Copy::Changed);
        assert_eq!(machine.of(CopyKind::Environment, "Lojista"), Copy::None);
        let project = ProjectOf::Folder("/me/app".into());
        assert_eq!(project.with(json!({}))["projectRoot"], "/me/app");
        assert_eq!(left(&json!({ "ok": true })), Vec::<String>::new());
        assert_eq!(left(&json!({ "left": ["VPS"] })), ["VPS"]);
    }
}
