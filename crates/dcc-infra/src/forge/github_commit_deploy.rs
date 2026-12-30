//! The deploy of one commit, as GitHub reports it (Vercel, Netlify, Render,
//! an Actions job… all write there): whether it is ready and at which
//! address. Read with the person's `gh`, one or two calls a look.

use dcc_core::domain::browser::validate_browser_url;
use serde_json::Value;

use super::github_read::{deployment_statuses_argv, deployments_argv};
use super::github_read_run::{GithubTarget, Gh};

const MAX_DEPLOYMENTS: u32 = 30;
const MAX_NOTE_CHARS: usize = 200;

/// The commit's deployment in an environment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitDeployment {
    pub id: u64,
    /// GitHub itself marks it as the live site's.
    pub production: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeployLook {
    Building,
    Ready { url: String },
    Failed { note: String, link: String },
    /// Ready, with no address to open.
    NoAddress,
}

fn text<'a>(raw: &'a Value, key: &str) -> &'a str {
    raw.get(key).and_then(Value::as_str).unwrap_or_default().trim()
}

fn web_address(address: &str) -> Option<String> {
    address.starts_with("https://").then_some(())?;
    validate_browser_url(address).ok()?;
    Some(address.to_string())
}

/// The newest deployment in `environment`, else the names of the
/// environments this commit did go to.
fn pick(raw: &Value, environment: &str) -> Result<CommitDeployment, Vec<String>> {
    let all = raw.as_array().map(Vec::as_slice).unwrap_or_default();
    let wanted = environment.trim().to_lowercase();
    if let Some(found) = all.iter().find(|one| text(one, "environment").to_lowercase() == wanted) {
        if let Some(id) = found.get("id").and_then(Value::as_u64) {
            return Ok(CommitDeployment {
                id,
                production: found.get("production_environment").and_then(Value::as_bool)
                    == Some(true),
            });
        }
    }
    let mut names: Vec<String> = Vec::new();
    for one in all {
        let name = text(one, "environment").to_string();
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    Err(names)
}

/// What the statuses say, the newest first. `inactive` only means a newer
/// deploy took the environment: this one's address is in the status before.
fn verdict(raw: &Value) -> DeployLook {
    let all = raw.as_array().map(Vec::as_slice).unwrap_or_default();
    let Some(newest) = all.iter().find(|one| text(one, "state") != "inactive") else {
        return if all.is_empty() {
            DeployLook::Building
        } else {
            DeployLook::NoAddress
        };
    };
    match text(newest, "state") {
        "success" => all
            .iter()
            .find_map(|one| web_address(text(one, "environment_url")))
            .map_or(DeployLook::NoAddress, |url| DeployLook::Ready { url }),
        "failure" | "error" => {
            let link = [text(newest, "log_url"), text(newest, "target_url")]
                .into_iter()
                .find_map(web_address);
            DeployLook::Failed {
                note: text(newest, "description")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(MAX_NOTE_CHARS)
                    .collect(),
                link: link.unwrap_or_default(),
            }
        }
        _ => DeployLook::Building,
    }
}

/// The deployment of `sha` in `environment`; `Err` of the inner one: where
/// else the commit went, maybe nowhere.
pub fn find(
    target: &GithubTarget,
    sha: &str,
    environment: &str,
) -> Result<Result<CommitDeployment, Vec<String>>, String> {
    let argv = deployments_argv(&target.host, &target.repo, Some(sha), None, MAX_DEPLOYMENTS);
    Ok(pick(&Gh::new(target)?.json(&argv)?, environment))
}

pub fn look(target: &GithubTarget, id: u64) -> Result<DeployLook, String> {
    let argv = deployment_statuses_argv(&target.host, &target.repo, id);
    Ok(verdict(&Gh::new(target)?.json(&argv)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_newest_of_the_environment_is_the_commits() {
        let raw = json!([
            {"id": 9, "environment": "Production", "production_environment": true},
            {"id": 7, "environment": "Preview", "production_environment": false},
            {"id": 5, "environment": "Preview"},
        ]);
        let preview = pick(&raw, " preview ").unwrap();
        assert_eq!((preview.id, preview.production), (7, false));
        assert!(pick(&raw, "Production").unwrap().production);
        assert_eq!(pick(&raw, "Staging").unwrap_err(), ["Production", "Preview"]);
        assert!(pick(&json!([]), "Preview").unwrap_err().is_empty());
    }

    #[test]
    fn a_deploy_is_ready_only_with_its_own_address() {
        assert_eq!(verdict(&json!([])), DeployLook::Building);
        assert_eq!(verdict(&json!([{"state": "in_progress"}])), DeployLook::Building);
        let ready = json!({"state": "success", "environment_url": "https://loja-a1.vercel.app"});
        let url = "https://loja-a1.vercel.app".to_string();
        assert_eq!(verdict(&json!([ready])), DeployLook::Ready { url: url.clone() });
        // A newer deploy of another branch took the environment.
        assert_eq!(verdict(&json!([{"state": "inactive"}, ready])), DeployLook::Ready { url });
        for address in ["", "javascript:alert(1)"] {
            let bare = json!([{"state": "success", "environment_url": address}]);
            assert_eq!(verdict(&bare), DeployLook::NoAddress);
        }
        let failed = json!([{
            "state": "failure", "description": "Build\n failed", "environment_url": "https://x.test",
            "log_url": "https://vercel.com/a/b"
        }]);
        assert_eq!(
            verdict(&failed),
            DeployLook::Failed { note: "Build failed".into(), link: "https://vercel.com/a/b".into() }
        );
    }
}
