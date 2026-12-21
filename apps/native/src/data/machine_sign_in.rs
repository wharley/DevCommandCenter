//! "Entrar" on a machine from this computer (`docs/mockups/
//! provedores-preparar-maquina.html`, screen 3, local): the machine runs
//! the CLI's own login and answers, through `/api/v1/machine/sign-in`, the
//! link and code the person needs here; GitHub's `gh` the same way.

use serde::Deserialize;
use serde_json::json;

use super::desktop_api::{ApiError, DesktopApi};

/// How a provider's login reaches the person (`crate::machine_sign_in`
/// on the machine).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A code typed on the maker's page: Codex, GitHub, AWS.
    OneTimeCode,
    /// A link whose page shows a code to paste back: Claude.
    PastedCode,
    /// A link; the CLI notices by itself: Grok, Cursor.
    Link,
}

pub fn kind(provider_id: &str) -> Option<Kind> {
    Some(match provider_id {
        "codex" | "github" | "aws" => Kind::OneTimeCode,
        "claude_code" => Kind::PastedCode,
        "grok" | "cursor" => Kind::Link,
        _ => return None,
    })
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum State {
    Starting,
    #[serde(rename_all = "camelCase")]
    Prompt {
        url: String,
        user_code: Option<String>,
        needs_code: bool,
    },
    Verifying,
    SignedIn,
    Failed {
        message: String,
    },
    Cancelled,
}

impl State {
    pub fn ended(&self) -> bool {
        matches!(
            self,
            State::SignedIn | State::Failed { .. } | State::Cancelled
        )
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Flow {
    pub id: String,
    pub provider_id: String,
    #[serde(flatten)]
    pub state: State,
}

/// The machine's `gh` and who it is signed in as.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GitHub {
    pub installed: bool,
    pub signed_in: bool,
    pub user: Option<String>,
}

fn parsed<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> Result<T, ApiError> {
    serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
}

impl DesktopApi {
    /// Starts the login on this API's machine (or joins the one running).
    /// `account_id` signs that account of the machine in, else its own login.
    pub fn machine_sign_in(
        &self,
        provider_id: &str,
        account_id: Option<&str>,
    ) -> Result<Flow, ApiError> {
        parsed(self.post(
            "/api/v1/machine/sign-in",
            &json!({ "providerId": provider_id, "accountId": account_id }),
        )?)
    }

    pub fn machine_sign_in_status(&self, flow_id: &str) -> Result<Flow, ApiError> {
        parsed(self.get(&format!("/api/v1/machine/sign-in/{flow_id}"))?)
    }

    /// The code Claude's page showed, passed to the login there.
    pub fn machine_sign_in_code(&self, flow_id: &str, code: &str) -> Result<Flow, ApiError> {
        parsed(self.post(
            &format!("/api/v1/machine/sign-in/{flow_id}/code"),
            &json!({ "code": code }),
        )?)
    }

    pub fn machine_sign_in_cancel(&self, flow_id: &str) -> Result<(), ApiError> {
        self.post(
            &format!("/api/v1/machine/sign-in/{flow_id}/cancel"),
            &json!({}),
        )
        .map(|_| ())
    }

    pub fn machine_github(&self) -> Result<GitHub, ApiError> {
        parsed(self.get("/api/v1/machine/github")?)
    }

    /// "Mudar": the machine's git name and e-mail become these.
    pub fn machine_set_git(&self, name: &str, email: &str) -> Result<(), ApiError> {
        self.post(
            "/api/v1/machine/prepare",
            &json!({ "agents": [], "git": { "name": name, "email": email, "replace": true } }),
        )
        .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_machine_answers() {
        let flow: Flow = serde_json::from_value(json!({
            "id": "f", "providerId": "codex", "accountId": null,
            "state": "prompt", "url": "https://auth.openai.com/codex/device",
            "userCode": "AB12-CD34", "needsCode": false
        }))
        .unwrap();
        assert_eq!(
            flow.state,
            State::Prompt {
                url: "https://auth.openai.com/codex/device".into(),
                user_code: Some("AB12-CD34".into()),
                needs_code: false,
            }
        );
        let failed: Flow = serde_json::from_value(json!({
            "id": "f", "providerId": "grok", "state": "failed", "message": "x"
        }))
        .unwrap();
        assert!(failed.state.ended());
        let gh: GitHub = serde_json::from_value(json!({
            "installed": true, "signedIn": true, "user": "wharley"
        }))
        .unwrap();
        assert_eq!(gh.user.as_deref(), Some("wharley"));
    }
}
