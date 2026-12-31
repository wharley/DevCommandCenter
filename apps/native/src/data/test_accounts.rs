//! The project's test accounts on this computer (`/api/v1/testing/accounts`):
//! what the page shows of them, and what the person writes. A password goes
//! only that way, from this Mac's page to this Mac's desktop.

use dcc_infra::test_accounts::AccountSummary;
use serde::Deserialize;
use serde_json::json;

use super::desktop_api::{ApiError, DesktopApi};
use super::test_copies::left;

/// What the form has; an empty secret keeps the one there.
#[derive(Clone, Default)]
pub struct WrittenAccount {
    pub previous: String,
    pub name: String,
    pub login: String,
    pub password: String,
    pub totp: String,
    pub forget_totp: bool,
    pub sites: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Accounts {
    accounts: Vec<AccountSummary>,
}

impl DesktopApi {
    pub fn test_accounts(
        &self,
        task: &str,
        names: &[String],
    ) -> Result<Vec<AccountSummary>, ApiError> {
        let answer = self.post(
            "/api/v1/testing/accounts",
            &json!({ "workspaceId": task, "names": names }),
        )?;
        Ok(serde_json::from_value::<Accounts>(answer)
            .unwrap_or_default()
            .accounts)
    }

    pub fn save_test_account(
        &self,
        root: &str,
        task: &str,
        account: &WrittenAccount,
    ) -> Result<Vec<String>, ApiError> {
        self.post(
            "/api/v1/testing/accounts/save",
            &json!({
                "checkoutRoot": root,
                "workspaceId": task,
                "previous": account.previous,
                "name": account.name,
                "account": {
                    "login": account.login,
                    "password": account.password,
                    "totp": account.totp,
                    "forgetTotp": account.forget_totp,
                    "sites": account.sites,
                },
            }),
        )
        .map(|answer| left(&answer))
    }

    pub fn delete_test_account(&self, root: &str, task: &str, name: &str) -> Result<Vec<String>, ApiError> {
        self.post(
            "/api/v1/testing/accounts/delete",
            &json!({ "checkoutRoot": root, "workspaceId": task, "name": name }),
        )
        .map(|answer| left(&answer))
    }

    /// "Assumir": DCC stops filling and the person signs in.
    pub fn take_over_sign_in(&self, session: &str) -> Result<(), ApiError> {
        self.post(
            "/api/v1/tests/sign-in/take-over",
            &json!({ "sessionId": session }),
        )
        .map(|_| ())
    }
}
