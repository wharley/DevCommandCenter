use crate::forge::accounts::backend_for;
use crate::forge::remote::resolve_workspace_forge_target;
use crate::forge::{github, gitlab};
use dcc_core::domain::forge::ForgeCliProvider;

#[derive(Debug, Clone)]
pub struct ResolvedCliStatus {
    pub provider: ForgeCliProvider,
    pub cli_name: String,
    pub hostname: String,
    pub ready: bool,
    pub login: Option<String>,
    pub logins: Vec<String>,
    pub message: String,
    pub login_command: String,
}

#[derive(Debug, Clone)]
pub struct ResolvedChangeRequestStatus {
    pub provider: String,
    pub host: Option<String>,
    pub number: Option<u32>,
    pub title: Option<String>,
    pub url: Option<String>,
    pub head_branch: Option<String>,
    pub base_branch: Option<String>,
    pub state: Option<String>,
    pub is_draft: bool,
    pub mergeable: Option<String>,
    pub merge_state_status: Option<String>,
    /// Whether a check failed, when the forge said which checks ran.
    pub checks_failing: Option<bool>,
    /// The commit it was read at: what the request carries.
    pub head_sha: Option<String>,
    /// When it was merged (RFC 3339).
    pub merged_at: Option<String>,
}

/// Whether any check of a GitHub `statusCheckRollup` failed (the conclusions
/// the code column's "fix checks" reads as failures); `None` without one. A
/// check still running is not a failure.
pub fn rollup_has_failure(rollup: Option<&serde_json::Value>) -> Option<bool> {
    let checks = rollup?.as_array()?;
    Some(checks.iter().any(|check| {
        let field = |key: &str| {
            check
                .get(key)
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_ascii_lowercase()
        };
        matches!(
            field("conclusion").as_str(),
            "failure" | "timed_out" | "cancelled" | "action_required" | "startup_failure"
        ) || matches!(field("state").as_str(), "failure" | "error")
    }))
}

#[derive(Debug, Clone)]
pub struct ResolvedGitAuth {
    pub host: String,
    pub git_http_authorization: String,
    pub envs: Vec<(String, String)>,
}

pub fn resolve_forge_cli_status(
    provider: ForgeCliProvider,
    host: &str,
) -> Result<ResolvedCliStatus, String> {
    resolve_forge_cli_status_with_options(provider, host, false)
}

pub fn resolve_forge_cli_status_with_options(
    provider: ForgeCliProvider,
    host: &str,
    force_refresh: bool,
) -> Result<ResolvedCliStatus, String> {
    let backend = backend_for(provider);
    let result = backend
        .auth_status(host, force_refresh)
        .map(|status| (status.logins, status.active_login));

    match result {
        Ok((logins, login)) if !logins.is_empty() => {
            let message = if logins.len() == 1 {
                format!(
                    "Logged in as {}",
                    login.as_deref().unwrap_or(logins[0].as_str())
                )
            } else {
                format!("{} accounts available: {}", logins.len(), logins.join(", "))
            };
            Ok(ResolvedCliStatus {
                provider,
                cli_name: backend.cli_name().to_string(),
                hostname: host.to_string(),
                ready: true,
                login,
                logins,
                message,
                login_command: backend.login_command(host),
            })
        }
        Ok(_) => Ok(ResolvedCliStatus {
            provider,
            cli_name: backend.cli_name().to_string(),
            hostname: host.to_string(),
            ready: false,
            login: None,
            logins: Vec::new(),
            message: format!(
                "Run `{}` to connect {} locally.",
                backend.login_command(host),
                backend.provider_label()
            ),
            login_command: backend.login_command(host),
        }),
        Err(message) => Ok(ResolvedCliStatus {
            provider,
            cli_name: backend.cli_name().to_string(),
            hostname: host.to_string(),
            ready: false,
            login: None,
            logins: Vec::new(),
            message,
            login_command: backend.login_command(host),
        }),
    }
}

pub fn resolve_forge_git_auth(
    provider: ForgeCliProvider,
    host: &str,
    login: Option<&str>,
) -> Result<Option<ResolvedGitAuth>, String> {
    let requested_login = login.map(str::trim).filter(|value| !value.is_empty());
    if requested_login.is_none() {
        return Ok(None);
    }

    let backend = backend_for(provider);
    let Some(auth) = backend.resolve_auth_context(host, requested_login)? else {
        return Ok(None);
    };
    Ok(Some(ResolvedGitAuth {
        host: host.to_string(),
        git_http_authorization: auth.git_http_authorization,
        envs: auth.envs,
    }))
}

pub fn resolve_workspace_change_request_status(
    root: &str,
    branch: &str,
    branch_hints: &[String],
    head_sha: Option<&str>,
    login: Option<&str>,
) -> Result<Option<ResolvedChangeRequestStatus>, String> {
    let target = resolve_workspace_forge_target(root)?;
    match target {
        Some(target) if target.provider == ForgeCliProvider::Gitlab => {
            let raw_mr = gitlab::resolve_change_request_json(root, branch, &target, login)?;
            let Some(raw_mr) = raw_mr else {
                return Ok(None);
            };
            Ok(Some(ResolvedChangeRequestStatus {
                provider: "gitlab".to_string(),
                host: Some(target.remote.host.clone()),
                number: raw_mr
                    .get("iid")
                    .and_then(|value| value.as_u64())
                    .map(|value| value as u32),
                title: raw_mr
                    .get("title")
                    .and_then(|value| value.as_str())
                    .map(ToString::to_string),
                url: raw_mr
                    .get("web_url")
                    .and_then(|value| value.as_str())
                    .map(ToString::to_string),
                merged_at: raw_mr
                    .get("merged_at")
                    .and_then(|value| value.as_str())
                    .map(ToString::to_string),
                head_sha: raw_mr
                    .get("sha")
                    .and_then(|value| value.as_str())
                    .map(ToString::to_string),
                head_branch: raw_mr
                    .get("source_branch")
                    .and_then(|value| value.as_str())
                    .map(ToString::to_string),
                base_branch: raw_mr
                    .get("target_branch")
                    .and_then(|value| value.as_str())
                    .map(ToString::to_string),
                state: gitlab::map_state(raw_mr.get("state").and_then(|value| value.as_str())),
                is_draft: raw_mr
                    .get("draft")
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false),
                mergeable: gitlab::map_mergeable(&raw_mr),
                merge_state_status: raw_mr
                    .get("detailed_merge_status")
                    .and_then(|value| value.as_str())
                    .or_else(|| raw_mr.get("merge_status").and_then(|value| value.as_str()))
                    .map(ToString::to_string),
                checks_failing: None,
            }))
        }
        _ => {
            let github_host = target
                .as_ref()
                .map(|target| target.remote.host.as_str())
                .unwrap_or("github.com");
            let raw_pr = github::resolve_change_request_json(
                root,
                github_host,
                branch_hints,
                head_sha,
                login,
            )?;
            let Some(raw_pr) = raw_pr else {
                return Ok(None);
            };
            let state = raw_pr
                .get("state")
                .and_then(|value| value.as_str())
                .map(|value| value.to_lowercase());
            let state = match state.as_deref() {
                Some("open") | Some("opened") => Some("open".to_string()),
                Some("closed") => Some("closed".to_string()),
                Some("merged") => Some("merged".to_string()),
                _ => None,
            };

            Ok(Some(ResolvedChangeRequestStatus {
                provider: "github".to_string(),
                host: target.as_ref().map(|target| target.remote.host.clone()),
                number: raw_pr
                    .get("number")
                    .and_then(|value| value.as_u64())
                    .map(|value| value as u32),
                title: raw_pr
                    .get("title")
                    .and_then(|value| value.as_str())
                    .map(ToString::to_string),
                url: raw_pr
                    .get("url")
                    .and_then(|value| value.as_str())
                    .map(ToString::to_string),
                merged_at: raw_pr
                    .get("mergedAt")
                    .and_then(|value| value.as_str())
                    .map(ToString::to_string),
                head_sha: raw_pr
                    .get("headRefOid")
                    .and_then(|value| value.as_str())
                    .map(ToString::to_string),
                head_branch: raw_pr
                    .get("headRefName")
                    .and_then(|value| value.as_str())
                    .map(ToString::to_string),
                base_branch: raw_pr
                    .get("baseRefName")
                    .and_then(|value| value.as_str())
                    .map(ToString::to_string),
                state,
                is_draft: raw_pr
                    .get("isDraft")
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false),
                mergeable: raw_pr
                    .get("mergeable")
                    .and_then(|value| value.as_str())
                    .map(ToString::to_string),
                merge_state_status: raw_pr
                    .get("mergeStateStatus")
                    .and_then(|value| value.as_str())
                    .map(ToString::to_string),
                checks_failing: rollup_has_failure(raw_pr.get("statusCheckRollup")),
            }))
        }
    }
}

pub fn view_workspace_change_request(root: &str, login: Option<&str>) -> Result<(), String> {
    match resolve_workspace_forge_target(root)? {
        Some(target) if target.provider == ForgeCliProvider::Gitlab => {
            gitlab::view_change_request_web(root, &target.remote.host, login)
        }
        Some(target) => github::view_change_request_web(root, &target.remote.host, login),
        None => github::view_change_request_web(root, "github.com", login),
    }
}

pub fn view_workspace_change_request_source(
    root: &str,
    url: &str,
    number: Option<u32>,
    login: Option<&str>,
) -> Result<(), String> {
    match resolve_workspace_forge_target(root)? {
        Some(target) if target.provider == ForgeCliProvider::Gitlab => {
            let number = number
                .ok_or_else(|| "The imported merge request number is unavailable.".to_string())?;
            gitlab::view_change_request_number_web(root, &target.remote.host, number, login)
        }
        Some(target) => github::view_change_request_url_web(root, &target.remote.host, url, login),
        None => github::view_change_request_url_web(root, "github.com", url, login),
    }
}

pub fn merge_workspace_change_request(
    root: &str,
    branch: &str,
    login: Option<&str>,
) -> Result<(), String> {
    match resolve_workspace_forge_target(root)? {
        Some(target) if target.provider == ForgeCliProvider::Gitlab => {
            gitlab::merge_change_request(root, branch, &target, login)
        }
        Some(target) => github::merge_change_request(root, &target.remote.host, login),
        None => github::merge_change_request(root, "github.com", login),
    }
}

pub fn merge_workspace_change_request_source(
    root: &str,
    url: &str,
    branch: &str,
    login: Option<&str>,
) -> Result<(), String> {
    match resolve_workspace_forge_target(root)? {
        Some(target) if target.provider == ForgeCliProvider::Gitlab => {
            gitlab::merge_change_request(root, branch, &target, login)
        }
        Some(target) => github::merge_change_request_url(root, &target.remote.host, url, login),
        None => github::merge_change_request_url(root, "github.com", url, login),
    }
}

pub fn create_workspace_change_request(
    root: &str,
    base_branch: &str,
    head_branch: &str,
    title: Option<&str>,
    body: Option<&str>,
    draft: bool,
    login: Option<&str>,
) -> Result<(), String> {
    match resolve_workspace_forge_target(root)? {
        Some(target) if target.provider == ForgeCliProvider::Gitlab => {
            gitlab::create_change_request(
                root,
                base_branch,
                head_branch,
                title,
                body,
                draft,
                &target.remote.host,
                login,
            )
        }
        Some(target) => github::create_change_request(
            root,
            base_branch,
            head_branch,
            title,
            body,
            draft,
            &target.remote.host,
            login,
        ),
        None => github::create_change_request(
            root,
            base_branch,
            head_branch,
            title,
            body,
            draft,
            "github.com",
            login,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_failed_check_is_a_failure() {
        let rollup = |checks: serde_json::Value| rollup_has_failure(Some(&checks));
        assert_eq!(rollup_has_failure(None), None);
        assert_eq!(
            rollup(serde_json::json!([
                {"__typename": "CheckRun", "status": "IN_PROGRESS", "conclusion": ""},
                {"__typename": "CheckRun", "status": "COMPLETED", "conclusion": "SUCCESS"},
                {"__typename": "CheckRun", "status": "COMPLETED", "conclusion": "SKIPPED"},
                {"__typename": "StatusContext", "state": "PENDING"}
            ])),
            Some(false)
        );
        assert_eq!(
            rollup(serde_json::json!([{"conclusion": "TIMED_OUT"}])),
            Some(true)
        );
        assert_eq!(rollup(serde_json::json!([{"state": "ERROR"}])), Some(true));
    }
}
