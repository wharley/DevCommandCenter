//! What the person decides of a test environment on this computer
//! (`/api/v1/testing/environments`): its access header and whether the
//! agent sends and pays there without asking. The header goes only that
//! way and never comes back.

use dcc_core::domain::project_testing::TestEnvironment;
use dcc_infra::test_environments::EnvironmentSummary;
use serde::Deserialize;
use serde_json::json;

use super::desktop_api::{ApiError, DesktopApi};
use super::test_copies::left;

/// What the form has; an empty header keeps the one there.
#[derive(Clone, Default)]
pub struct WrittenEnvironment {
    pub header: String,
    pub forget_header: bool,
    pub unasked: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Environments {
    environments: Vec<EnvironmentSummary>,
}

impl DesktopApi {
    pub fn test_environments(
        &self,
        task: &str,
        environments: &[TestEnvironment],
    ) -> Result<Vec<EnvironmentSummary>, ApiError> {
        let answer = self.post(
            "/api/v1/testing/environments",
            &json!({ "workspaceId": task, "environments": environments }),
        )?;
        Ok(serde_json::from_value::<Environments>(answer)
            .unwrap_or_default()
            .environments)
    }

    pub fn save_test_environment(
        &self,
        root: &str,
        task: &str,
        previous: &str,
        environment: &TestEnvironment,
        kept: &WrittenEnvironment,
    ) -> Result<Vec<String>, ApiError> {
        self.post(
            "/api/v1/testing/environments/save",
            &json!({
                "checkoutRoot": root,
                "workspaceId": task,
                "previous": previous,
                "environment": environment,
                "kept": {
                    "header": kept.header,
                    "forgetHeader": kept.forget_header,
                    "unasked": kept.unasked,
                },
            }),
        )
        .map(|answer| left(&answer))
    }

    pub fn delete_test_environment(
        &self,
        root: &str,
        task: &str,
        name: &str,
    ) -> Result<Vec<String>, ApiError> {
        self.post(
            "/api/v1/testing/environments/delete",
            &json!({ "checkoutRoot": root, "workspaceId": task, "name": name }),
        )
        .map(|answer| left(&answer))
    }
}
