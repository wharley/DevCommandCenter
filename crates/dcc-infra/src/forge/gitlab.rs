use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::forge::accounts::{AuthCheck, ForgeCliAccountProfile, RepoAccess};
use crate::forge::remote::WorkspaceForgeTarget;
use crate::forge::{resolve_cli_binary, run_forge_cli_command};
use crate::git::{git_output_err, run_git_output};

#[derive(Debug, Clone)]
pub struct GitlabCliAuthStatus {
    pub logins: Vec<String>,
    pub active_login: Option<String>,
}

#[derive(Clone)]
struct CachedGitlabAuthStatus {
    status: GitlabCliAuthStatus,
    cached_at: Instant,
}

/// The polls (merge requests, reviews, pipelines) ask several times a minute; a sign-in made
/// elsewhere shows within this.
const GITLAB_AUTH_STATUS_CACHE_TTL: Duration = Duration::from_secs(30);

static GITLAB_AUTH_STATUS_CACHE: LazyLock<
    Mutex<std::collections::HashMap<String, CachedGitlabAuthStatus>>,
> = LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));

#[derive(Clone)]
struct CachedGitlabProfile {
    profile: GitlabUserProfile,
    cached_at: Instant,
}

static GITLAB_PROFILE_CACHE: LazyLock<
    Mutex<std::collections::HashMap<String, CachedGitlabProfile>>,
> = LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));

#[derive(Debug, Clone)]
pub struct GitlabAuthContext {
    pub envs: Vec<(String, String)>,
    pub git_http_authorization: String,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct GitlabDiscussionAuthor {
    pub username: Option<String>,
    pub avatar_url: Option<String>,
    pub web_url: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct GitlabDiscussionLinePosition {
    pub old_line: Option<i64>,
    pub new_line: Option<i64>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct GitlabDiscussionLineRange {
    pub start: GitlabDiscussionLinePosition,
    pub end: GitlabDiscussionLinePosition,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct GitlabDiscussionPosition {
    pub old_path: Option<String>,
    pub new_path: Option<String>,
    pub old_line: Option<i64>,
    pub new_line: Option<i64>,
    pub head_sha: Option<String>,
    pub line_range: Option<GitlabDiscussionLineRange>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct GitlabDiscussionNote {
    pub id: i64,
    pub body: Option<String>,
    pub author: Option<GitlabDiscussionAuthor>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub system: Option<bool>,
    pub resolvable: Option<bool>,
    pub resolved: Option<bool>,
    pub position: Option<GitlabDiscussionPosition>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct GitlabDiscussion {
    pub id: String,
    pub notes: Vec<GitlabDiscussionNote>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct GitlabPipeline {
    pub id: u64,
    pub sha: String,
    #[serde(rename = "ref")]
    pub ref_name: Option<String>,
    pub status: String,
    pub source: Option<String>,
    pub web_url: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub duration: Option<f64>,
    pub queued_duration: Option<f64>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct GitlabJobArtifact {
    pub file_type: Option<String>,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct GitlabPipelineJob {
    pub id: u64,
    pub name: String,
    pub stage: String,
    pub status: String,
    pub duration: Option<f64>,
    pub queued_duration: Option<f64>,
    pub web_url: Option<String>,
    pub allow_failure: Option<bool>,
    pub archived: Option<bool>,
    #[serde(default)]
    pub artifacts: Vec<GitlabJobArtifact>,
}

impl GitlabPipelineJob {
    pub fn trace_size(&self) -> Option<u64> {
        self.artifacts
            .iter()
            .find(|artifact| artifact.file_type.as_deref() == Some("trace"))
            .and_then(|artifact| artifact.size)
    }

    pub fn is_retryable(&self) -> bool {
        !self.archived.unwrap_or(false)
            && matches!(self.status.as_str(), "failed" | "canceled" | "success")
    }
}

#[derive(Debug, Clone)]
pub struct GitlabJobTrace {
    pub content: String,
    pub truncated: bool,
    pub loaded_bytes: u64,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct GitlabReviewUser {
    pub username: Option<String>,
    pub name: Option<String>,
    pub avatar_url: Option<String>,
    pub web_url: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct GitlabReviewer {
    pub user: GitlabReviewUser,
    pub state: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct GitlabApproval {
    pub user: GitlabReviewUser,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct GitlabApprovals {
    pub approvals_required: Option<u32>,
    pub approvals_left: Option<u32>,
    pub approved: Option<bool>,
    #[serde(default)]
    pub approved_by: Vec<GitlabApproval>,
}

#[derive(Debug, Clone)]
pub struct GitlabMergeRequestReview {
    pub detail: Value,
    pub reviewers: Option<Vec<GitlabReviewer>>,
    pub approvals: Option<GitlabApprovals>,
}

#[derive(Debug, Clone, serde::Deserialize)]
struct GitlabUserProfile {
    username: Option<String>,
    name: Option<String>,
    avatar_url: Option<String>,
    public_email: Option<String>,
    email: Option<String>,
}

fn trim_glab_status_prefix(raw: &str) -> &str {
    raw.trim_start_matches(|c: char| {
        c.is_whitespace() || c == '✓' || c == '✗' || c == '*' || c == '-' || c == '•'
    })
}

fn parse_glab_logged_in_pairs(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let body = trim_glab_status_prefix(raw);
        let Some(after_to) = body.strip_prefix("Logged in to ") else {
            continue;
        };
        let Some((host, after_as)) = after_to.split_once(" as ") else {
            continue;
        };
        let host = host.trim().trim_end_matches(['.', ',', ';', ':']);
        let login = after_as
            .split(|c: char| c.is_whitespace() || c == '(' || c == ')')
            .next()
            .unwrap_or("")
            .trim_end_matches(['.', ',', ';', ':']);
        if !host.is_empty() && !login.is_empty() {
            out.push((host.to_string(), login.to_string()));
        }
    }
    out
}

fn parse_glab_authenticated_hosts(text: &str) -> Vec<String> {
    let mut hosts = parse_glab_logged_in_pairs(text)
        .into_iter()
        .map(|(host, _)| host)
        .collect::<Vec<_>>();
    hosts.sort();
    hosts.dedup();
    hosts
}

fn looks_like_gitlab_unauthenticated(message: &str) -> bool {
    let normalized = message.to_ascii_lowercase();
    normalized.contains("no token found")
        // Since 1.96: "… has not been authenticated with glab".
        || normalized.contains("been authenticated with glab")
        || normalized.contains("not logged in")
        || normalized.contains("not logged into")
        || normalized.contains("unauthenticated")
}

fn looks_like_gitlab_missing_repo_access(message: &str) -> bool {
    let normalized = message.to_ascii_lowercase();
    normalized.contains("not found")
        || normalized.contains("404")
        || normalized.contains("403")
        || normalized.contains("forbidden")
        || normalized.contains("401")
        || normalized.contains("unauthorized")
}

fn extract_glab_token(text: &str) -> Option<String> {
    for raw in text.lines() {
        let line = trim_glab_status_prefix(raw);
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if let Some((_, value)) = line.split_once(':') {
            let label = lower.split_once(':').map(|(label, _)| label.trim());
            if matches!(
                label,
                Some("token" | "access token" | "token found" | "access token found")
            ) || label.is_some_and(|label| label.starts_with("token found in ")) {
                let token = value.trim();
                if !token.is_empty() && !token.chars().all(|c| c == '*') {
                    return Some(token.to_string());
                }
            }
        }
    }
    None
}

fn canonical_gitlab_username(host: &str) -> Option<String> {
    let profile = fetch_gitlab_profile(host).ok()?;
    profile
        .username
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string)
}

fn encode_percent(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        let is_unreserved =
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if is_unreserved {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}

fn last_commit_title(root: &str) -> Result<String, String> {
    let output = run_git_output(root, &["log", "-1", "--pretty=%s"])?;
    if !output.status.success() {
        return Err(git_output_err("git log -1 --pretty=%s", &output.stderr));
    }
    let title = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if title.is_empty() {
        return Ok("Update branch".to_string());
    }
    Ok(title)
}

pub fn auth_status(host: &str) -> Result<GitlabCliAuthStatus, String> {
    auth_status_with_options(host, false)
}

pub fn list_logins(host: &str, force_refresh: bool) -> Result<Vec<String>, String> {
    Ok(auth_status_with_options(host, force_refresh)?.logins)
}

pub fn check_auth(host: &str, login: &str) -> AuthCheck {
    match auth_status(host) {
        Ok(status) if status.logins.iter().any(|candidate| candidate == login) => {
            AuthCheck::LoggedIn
        }
        Ok(_) => AuthCheck::LoggedOut,
        Err(_) => AuthCheck::Indeterminate,
    }
}

static AUTHENTICATED_HOSTS: crate::forge::HostsCache =
    crate::forge::HostsCache::new(GITLAB_AUTH_STATUS_CACHE_TTL);

pub fn list_authenticated_hosts(force_refresh: bool) -> Result<Vec<String>, String> {
    AUTHENTICATED_HOSTS.get_or(force_refresh, || read_authenticated_hosts(force_refresh))
}

/// `glab auth status` for all its hosts. Without `--all`, one that knows it
/// answers for the default host only.
pub(super) fn status_of_every_host() -> Result<(bool, String), String> {
    let glab = resolve_cli_binary("glab")?;
    let ask = |args: &[&str]| {
        run_forge_cli_command(&glab, |command| {
            command.args(args);
        })
        .map(|output| {
            (
                output.status.success(),
                format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                ),
            )
        })
    };
    let answer = ask(&["auth", "status", "--all"])?;
    if answer.1.contains("nknown flag: --all") {
        return ask(&["auth", "status"]);
    }
    Ok(answer)
}

fn read_authenticated_hosts(force_refresh: bool) -> Result<Vec<String>, String> {
    let (ok, combined) = status_of_every_host()?;

    // One host signed out makes the whole answer a failure: the others are
    // still signed in.
    if !ok && parse_glab_authenticated_hosts(&combined).is_empty() {
        if looks_like_gitlab_unauthenticated(&combined) {
            return Ok(Vec::new());
        }

        let trimmed = combined.trim();
        return Err(if trimmed.is_empty() {
            "GitLab CLI authentication failed.".to_string()
        } else {
            trimmed.to_string()
        });
    }

    let hosts = parse_glab_authenticated_hosts(&combined);
    if force_refresh {
        for host in &hosts {
            auth_status_cache::invalidate(host);
            profile_cache::invalidate(host);
        }
    }
    Ok(hosts)
}

pub fn auth_status_with_options(
    host: &str,
    force_refresh: bool,
) -> Result<GitlabCliAuthStatus, String> {
    if !force_refresh {
        if let Some(cached) = auth_status_cache::get(host) {
            return Ok(cached);
        }
    } else {
        auth_status_cache::invalidate(host);
    }

    let glab = resolve_cli_binary("glab")?;
    let output = run_forge_cli_command(&glab, |command| {
        command.args(["auth", "status", "--hostname", host]);
    })?;

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let combined = format!("{stdout}\n{stderr}");

    if !output.status.success() {
        if looks_like_gitlab_unauthenticated(&combined) {
            let status = GitlabCliAuthStatus {
                logins: Vec::new(),
                active_login: None,
            };
            auth_status_cache::put(host, status.clone());
            return Ok(status);
        }

        let trimmed = combined.trim();
        return Err(if trimmed.is_empty() {
            "GitLab CLI authentication failed.".to_string()
        } else {
            trimmed.to_string()
        });
    }

    let mut logins = parse_glab_logged_in_pairs(&combined)
        .into_iter()
        .filter_map(|(entry_host, login)| (entry_host == host).then_some(login))
        .collect::<Vec<_>>();
    if let Some(canonical) = canonical_gitlab_username(host) {
        logins = vec![canonical];
    }
    logins.dedup();
    let active_login = logins.first().cloned();
    let status = GitlabCliAuthStatus {
        logins,
        active_login,
    };
    auth_status_cache::put(host, status.clone());
    Ok(status)
}

pub fn list_accounts_for_host(
    host: &str,
    force_refresh: bool,
) -> Result<Vec<ForgeCliAccountProfile>, String> {
    let status = auth_status_with_options(host, force_refresh)?;
    if force_refresh {
        profile_cache::invalidate(host);
    }

    let profile = fetch_gitlab_profile(host).ok();
    Ok(status
        .logins
        .into_iter()
        .map(|login| ForgeCliAccountProfile {
            login,
            name: profile.as_ref().and_then(|profile| profile.name.clone()),
            avatar_url: profile
                .as_ref()
                .and_then(|profile| profile.avatar_url.clone()),
            email: profile
                .as_ref()
                .and_then(|profile| profile.public_email.clone().or(profile.email.clone())),
            active: true,
        })
        .collect())
}

const GITLAB_DEVELOPER_ACCESS_LEVEL: i32 = 30;

pub fn repo_access(
    host: &str,
    login: &str,
    owner: &str,
    name: &str,
) -> Result<RepoAccess, String> {
    let auth = match resolve_auth_context(host, Some(login)) {
        Ok(Some(auth)) => auth,
        Ok(None) => return Ok(RepoAccess::None),
        Err(error)
            if looks_like_gitlab_unauthenticated(&error)
                || error.contains("currently exposes the active account") =>
        {
            return Ok(RepoAccess::None);
        }
        Err(error) => return Err(error),
    };

    let path = format!("projects/{}", encode_percent(&format!("{owner}/{name}")));
    let glab = resolve_cli_binary("glab")?;
    let output = run_forge_cli_command(&glab, |command| {
        command
            .args(["api", "--hostname", host, path.as_str()])
            .envs(auth.envs.iter().map(|(key, value)| (key, value)));
    })?;
    if !output.status.success() {
        let detail = format!(
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        if looks_like_gitlab_unauthenticated(&detail)
            || looks_like_gitlab_missing_repo_access(&detail)
        {
            return Ok(RepoAccess::None);
        }
        return Err(detail.trim().to_string());
    }

    parse_project_push_permission(&output.stdout)
}

fn fetch_gitlab_profile(host: &str) -> Result<GitlabUserProfile, String> {
    if let Some(cached) = profile_cache::get(host) {
        return Ok(cached);
    }

    let glab = resolve_cli_binary("glab")?;
    let output = run_forge_cli_command(&glab, |command| {
        command.args(["api", "--hostname", host, "user"]);
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("`glab api user` failed for `{host}`.")
        } else {
            stderr
        });
    }

    let profile: GitlabUserProfile =
        serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())?;
    profile_cache::put(host, profile.clone());
    Ok(profile)
}

fn parse_project_push_permission(stdout: &[u8]) -> Result<RepoAccess, String> {
    let parsed: GitlabProjectPermissionsResponse =
        serde_json::from_slice(stdout).map_err(|error| error.to_string())?;
    let project_level = parsed
        .permissions
        .as_ref()
        .and_then(|permissions| permissions.project_access.as_ref())
        .and_then(|access| access.access_level);
    let group_level = parsed
        .permissions
        .as_ref()
        .and_then(|permissions| permissions.group_access.as_ref())
        .and_then(|access| access.access_level);

    if project_level.is_none() && group_level.is_none() {
        return Ok(RepoAccess::Probable);
    }

    let highest = project_level.unwrap_or(0).max(group_level.unwrap_or(0));
    Ok(if highest >= GITLAB_DEVELOPER_ACCESS_LEVEL {
        RepoAccess::Push
    } else {
        RepoAccess::None
    })
}

#[derive(Debug, serde::Deserialize)]
struct GitlabProjectPermissionsResponse {
    permissions: Option<GitlabProjectPermissions>,
}

#[derive(Debug, serde::Deserialize)]
struct GitlabProjectPermissions {
    project_access: Option<GitlabAccessLevel>,
    group_access: Option<GitlabAccessLevel>,
}

#[derive(Debug, serde::Deserialize)]
struct GitlabAccessLevel {
    access_level: Option<i32>,
}

mod auth_status_cache {
    use super::*;

    pub(super) fn get(host: &str) -> Option<GitlabCliAuthStatus> {
        let mut cache = GITLAB_AUTH_STATUS_CACHE.lock().ok()?;
        let fresh = cache
            .get(host)
            .filter(|entry| entry.cached_at.elapsed() < GITLAB_AUTH_STATUS_CACHE_TTL)
            .map(|entry| entry.status.clone());
        if fresh.is_some() {
            return fresh;
        }
        cache.remove(host);
        None
    }

    pub(super) fn put(host: &str, status: GitlabCliAuthStatus) {
        let Ok(mut cache) = GITLAB_AUTH_STATUS_CACHE.lock() else {
            return;
        };
        cache.insert(
            host.to_string(),
            CachedGitlabAuthStatus {
                status,
                cached_at: Instant::now(),
            },
        );
    }

    pub(super) fn invalidate(host: &str) {
        let Ok(mut cache) = GITLAB_AUTH_STATUS_CACHE.lock() else {
            return;
        };
        cache.remove(host);
    }
}

mod profile_cache {
    use super::*;

    const TTL: Duration = Duration::from_secs(30);

    pub(super) fn get(host: &str) -> Option<GitlabUserProfile> {
        let mut cache = GITLAB_PROFILE_CACHE.lock().ok()?;
        let fresh = cache
            .get(host)
            .filter(|entry| entry.cached_at.elapsed() < TTL)
            .map(|entry| entry.profile.clone());
        if fresh.is_some() {
            return fresh;
        }
        cache.remove(host);
        None
    }

    pub(super) fn put(host: &str, profile: GitlabUserProfile) {
        let Ok(mut cache) = GITLAB_PROFILE_CACHE.lock() else {
            return;
        };
        cache.insert(
            host.to_string(),
            CachedGitlabProfile {
                profile,
                cached_at: Instant::now(),
            },
        );
    }

    pub(super) fn invalidate(host: &str) {
        let Ok(mut cache) = GITLAB_PROFILE_CACHE.lock() else {
            return;
        };
        cache.remove(host);
    }
}

pub fn resolve_auth_context(
    host: &str,
    login: Option<&str>,
) -> Result<Option<GitlabAuthContext>, String> {
    let requested_login = login.map(str::trim).filter(|login| !login.is_empty());
    if requested_login.is_none() {
        return Ok(None);
    }

    let status = auth_status(host)?;
    if let Some(login) = requested_login {
        if status.active_login.as_deref() != Some(login) {
            return Err(format!(
                "GitLab CLI currently exposes the active account for `{host}` as `{}`. Switch the active `glab` account before using `{login}` in DCC.",
                status.active_login.as_deref().unwrap_or("unknown")
            ));
        }
    }

    let glab = resolve_cli_binary("glab")?;
    let output = run_forge_cli_command(&glab, |command| {
        command.args(["auth", "status", "--hostname", host, "--show-token"]);
    })?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let combined = format!("{stdout}\n{stderr}");
    if !output.status.success() {
        let trimmed = combined.trim();
        return Err(if trimmed.is_empty() {
            "Failed to resolve GitLab CLI token for the selected account.".to_string()
        } else {
            trimmed.to_string()
        });
    }

    let Some(token) = extract_glab_token(&combined) else {
        return Err("GitLab CLI did not expose a token for the selected account.".to_string());
    };
    let host_url = if host.starts_with("http://") || host.starts_with("https://") {
        host.to_string()
    } else {
        format!("https://{host}")
    };
    Ok(Some(GitlabAuthContext {
        envs: vec![
            ("GITLAB_HOST".to_string(), host_url.clone()),
            ("GL_HOST".to_string(), host_url),
            ("GITLAB_TOKEN".to_string(), token.clone()),
            ("GITLAB_ACCESS_TOKEN".to_string(), token.clone()),
            ("OAUTH_TOKEN".to_string(), token.clone()),
        ],
        git_http_authorization: format!("oauth2:{token}"),
    }))
}

pub fn resolve_change_request_json(
    root: &str,
    branch: &str,
    target: &WorkspaceForgeTarget,
    login: Option<&str>,
) -> Result<Option<Value>, String> {
    let auth = resolve_auth_context(&target.remote.host, login)?;
    let project_path = format!("{}/{}", target.remote.namespace, target.remote.repo);
    let endpoint = format!(
        "projects/{}/merge_requests?source_branch={}&state=all&order_by=updated_at&sort=desc&per_page=1",
        encode_percent(&project_path),
        encode_percent(branch),
    );
    let list_output = {
        let glab = resolve_cli_binary("glab")?;
        let mut command = Command::new(glab);
        command.current_dir(root).args([
            "api",
            "--hostname",
            &target.remote.host,
            endpoint.as_str(),
        ]);
        if let Some(auth) = auth.as_ref() {
            command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
        }
        command.output().map_err(|error| error.to_string())?
    };
    if !list_output.status.success() {
        return Ok(None);
    }

    let items: Value =
        serde_json::from_slice(&list_output.stdout).map_err(|error| error.to_string())?;
    let Some(first) = items.as_array().and_then(|entries| entries.first()) else {
        return Ok(None);
    };
    let Some(iid) = first.get("iid").and_then(|value| value.as_i64()) else {
        return Ok(Some(first.clone()));
    };

    let detail_endpoint = format!(
        "projects/{}/merge_requests/{iid}",
        encode_percent(&project_path),
    );
    let detail_output = {
        let glab = resolve_cli_binary("glab")?;
        let mut command = Command::new(glab);
        command.current_dir(root).args([
            "api",
            "--hostname",
            &target.remote.host,
            detail_endpoint.as_str(),
        ]);
        if let Some(auth) = auth.as_ref() {
            command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
        }
        command.output().map_err(|error| error.to_string())?
    };
    if !detail_output.status.success() {
        return Ok(Some(first.clone()));
    }

    let detail: Value =
        serde_json::from_slice(&detail_output.stdout).map_err(|error| error.to_string())?;
    Ok(Some(detail))
}

pub fn resolve_change_request_url_json(
    root: &str,
    target: &WorkspaceForgeTarget,
    iid: u32,
    login: Option<&str>,
) -> Result<Value, String> {
    let auth = resolve_auth_context(&target.remote.host, login)?;
    let project_path = format!("{}/{}", target.remote.namespace, target.remote.repo);
    let endpoint = format!(
        "projects/{}/merge_requests/{iid}",
        encode_percent(&project_path),
    );
    let glab = resolve_cli_binary("glab")?;
    let mut command = Command::new(glab);
    command
        .current_dir(root)
        .args(["api", "--hostname", &target.remote.host, endpoint.as_str()]);
    if let Some(auth) = auth.as_ref() {
        command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let output = command.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(git_output_err("glab api merge request", &output.stderr));
    }
    serde_json::from_slice::<Value>(&output.stdout)
        .map_err(|error| format!("Failed to decode GitLab merge request: {error}"))
}

pub fn resolve_project_json(
    root: &str,
    host: &str,
    project_id: u64,
    login: Option<&str>,
) -> Result<Value, String> {
    let auth = resolve_auth_context(host, login)?;
    let endpoint = format!("projects/{project_id}");
    let glab = resolve_cli_binary("glab")?;
    let mut command = Command::new(glab);
    command
        .current_dir(root)
        .args(["api", "--hostname", host, endpoint.as_str()]);
    if let Some(auth) = auth.as_ref() {
        command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let output = command.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(git_output_err("glab api project", &output.stderr));
    }
    serde_json::from_slice::<Value>(&output.stdout)
        .map_err(|error| format!("Failed to decode GitLab project: {error}"))
}

pub fn list_merge_request_discussions(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    merge_request_iid: u32,
    login: Option<&str>,
) -> Result<Vec<GitlabDiscussion>, String> {
    let auth = resolve_auth_context(host, login)?;
    let project_path = format!("{namespace}/{repo}");
    let endpoint = format!(
        "projects/{}/merge_requests/{merge_request_iid}/discussions?per_page=100",
        encode_percent(&project_path),
    );
    let glab = resolve_cli_binary("glab")?;
    let mut command = Command::new(glab);
    command
        .current_dir(root)
        .args(["api", "--hostname", host, "--paginate", endpoint.as_str()]);
    if let Some(auth) = auth.as_ref() {
        command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let output = command.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(git_output_err(
            "glab api merge request discussions",
            &output.stderr,
        ));
    }

    serde_json::from_slice::<Vec<GitlabDiscussion>>(&output.stdout)
        .map_err(|error| format!("Failed to decode GitLab merge request discussions: {error}"))
}

pub fn reply_to_merge_request_discussion_json(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    merge_request_iid: u32,
    discussion_id: &str,
    body: &str,
    login: Option<&str>,
) -> Result<Value, String> {
    let project_path = format!("{namespace}/{repo}");
    let endpoint = format!(
        "projects/{}/merge_requests/{merge_request_iid}/discussions/{discussion_id}/notes",
        encode_percent(&project_path),
    );
    run_hub_glab_json(
        root,
        host,
        login,
        &[
            "api",
            "--method",
            "POST",
            &endpoint,
            "--raw-field",
            &format!("body={body}"),
        ],
    )
}

pub fn set_merge_request_discussion_resolved_json(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    merge_request_iid: u32,
    discussion_id: &str,
    resolved: bool,
    login: Option<&str>,
) -> Result<Value, String> {
    let project_path = format!("{namespace}/{repo}");
    let endpoint = format!(
        "projects/{}/merge_requests/{merge_request_iid}/discussions/{discussion_id}",
        encode_percent(&project_path),
    );
    run_hub_glab_json(
        root,
        host,
        login,
        &[
            "api",
            "--method",
            "PUT",
            &endpoint,
            "--raw-field",
            &format!("resolved={resolved}"),
        ],
    )
}

fn run_api_json<T: serde::de::DeserializeOwned>(
    root: &str,
    host: &str,
    auth: Option<&GitlabAuthContext>,
    endpoint: &str,
    paginate: bool,
    label: &str,
) -> Result<T, String> {
    let glab = resolve_cli_binary("glab")?;
    let mut command = Command::new(glab);
    command.current_dir(root).args(["api", "--hostname", host]);
    if paginate {
        command.arg("--paginate");
    }
    command.arg(endpoint);
    if let Some(auth) = auth {
        command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let output = command.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(git_output_err(label, &output.stderr));
    }
    serde_json::from_slice::<T>(&output.stdout)
        .map_err(|error| format!("Failed to decode {label}: {error}"))
}

pub fn load_merge_request_review(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    merge_request_iid: u32,
    login: Option<&str>,
) -> Result<GitlabMergeRequestReview, String> {
    let auth = resolve_auth_context(host, login)?;
    let encoded_project = encode_percent(&format!("{namespace}/{repo}"));
    let detail_endpoint = format!(
        "projects/{encoded_project}/merge_requests/{merge_request_iid}?include_diverged_commits_count=true",
    );
    let detail = run_api_json(
        root,
        host,
        auth.as_ref(),
        &detail_endpoint,
        false,
        "GitLab merge request review state",
    )?;

    let reviewers_endpoint =
        format!("projects/{encoded_project}/merge_requests/{merge_request_iid}/reviewers");
    let reviewers = run_api_json(
        root,
        host,
        auth.as_ref(),
        &reviewers_endpoint,
        false,
        "GitLab merge request reviewers",
    )
    .ok();

    let approvals_endpoint =
        format!("projects/{encoded_project}/merge_requests/{merge_request_iid}/approvals");
    let approvals = run_api_json(
        root,
        host,
        auth.as_ref(),
        &approvals_endpoint,
        false,
        "GitLab merge request approvals",
    )
    .ok();

    Ok(GitlabMergeRequestReview {
        detail,
        reviewers,
        approvals,
    })
}

pub fn find_pipeline_for_sha(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    merge_request_iid: Option<u32>,
    head_sha: &str,
    login: Option<&str>,
) -> Result<Option<GitlabPipeline>, String> {
    let auth = resolve_auth_context(host, login)?;
    let project_path = format!("{namespace}/{repo}");
    let encoded_project = encode_percent(&project_path);

    let mut pipeline_id = None;
    if let Some(iid) = merge_request_iid {
        let endpoint =
            format!("projects/{encoded_project}/merge_requests/{iid}/pipelines?per_page=50",);
        let pipelines: Vec<GitlabPipeline> = run_api_json(
            root,
            host,
            auth.as_ref(),
            &endpoint,
            true,
            "GitLab merge request pipelines",
        )?;
        pipeline_id = pipelines
            .into_iter()
            .filter(|pipeline| pipeline.sha == head_sha)
            .max_by_key(|pipeline| pipeline.id)
            .map(|pipeline| pipeline.id);
    }

    if pipeline_id.is_none() {
        let endpoint = format!(
            "projects/{encoded_project}/pipelines?sha={}&order_by=id&sort=desc&per_page=20",
            encode_percent(head_sha),
        );
        let pipelines: Vec<GitlabPipeline> = run_api_json(
            root,
            host,
            auth.as_ref(),
            &endpoint,
            false,
            "GitLab pipelines",
        )?;
        pipeline_id = pipelines
            .into_iter()
            .find(|pipeline| pipeline.sha == head_sha)
            .map(|pipeline| pipeline.id);
    }

    let Some(pipeline_id) = pipeline_id else {
        return Ok(None);
    };
    pipeline_by_id_with_auth(root, host, &encoded_project, pipeline_id, auth.as_ref()).map(Some)
}

fn pipeline_by_id_with_auth(
    root: &str,
    host: &str,
    encoded_project: &str,
    pipeline_id: u64,
    auth: Option<&GitlabAuthContext>,
) -> Result<GitlabPipeline, String> {
    let endpoint = format!("projects/{encoded_project}/pipelines/{pipeline_id}");
    run_api_json(root, host, auth, &endpoint, false, "GitLab pipeline")
}

pub fn pipeline_by_id(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    pipeline_id: u64,
    login: Option<&str>,
) -> Result<GitlabPipeline, String> {
    let auth = resolve_auth_context(host, login)?;
    let encoded_project = encode_percent(&format!("{namespace}/{repo}"));
    pipeline_by_id_with_auth(root, host, &encoded_project, pipeline_id, auth.as_ref())
}

pub fn list_pipeline_jobs(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    pipeline_id: u64,
    login: Option<&str>,
) -> Result<Vec<GitlabPipelineJob>, String> {
    let auth = resolve_auth_context(host, login)?;
    let encoded_project = encode_percent(&format!("{namespace}/{repo}"));
    let endpoint = format!(
        "projects/{encoded_project}/pipelines/{pipeline_id}/jobs?include_retried=false&per_page=100",
    );
    run_api_json(
        root,
        host,
        auth.as_ref(),
        &endpoint,
        true,
        "GitLab pipeline jobs",
    )
}

const JOB_TRACE_LIMIT_BYTES: usize = 256 * 1024;

pub fn read_job_trace(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    job_id: u64,
    trace_size: Option<u64>,
    login: Option<&str>,
) -> Result<GitlabJobTrace, String> {
    let auth = resolve_auth_context(host, login)?;
    let encoded_project = encode_percent(&format!("{namespace}/{repo}"));
    let endpoint = format!("projects/{encoded_project}/jobs/{job_id}/trace");
    let glab = resolve_cli_binary("glab")?;
    let mut command = Command::new(glab);
    command.current_dir(root).args(["api", "--hostname", host]);
    let range_truncated = trace_size
        .map(|size| size > JOB_TRACE_LIMIT_BYTES as u64)
        .unwrap_or(false);
    if range_truncated {
        let start = trace_size
            .unwrap_or_default()
            .saturating_sub(JOB_TRACE_LIMIT_BYTES as u64);
        command.args(["-H", &format!("Range: bytes={start}-")]);
    }
    command
        .arg(endpoint)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(auth) = auth.as_ref() {
        command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }

    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        return Err("GitLab job log did not expose an output stream.".to_string());
    };
    let mut bytes = Vec::with_capacity(JOB_TRACE_LIMIT_BYTES + 1);
    stdout
        .take((JOB_TRACE_LIMIT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    let stream_truncated = bytes.len() > JOB_TRACE_LIMIT_BYTES;
    if stream_truncated {
        bytes.truncate(JOB_TRACE_LIMIT_BYTES);
        let _ = child.kill();
    }
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() && !stream_truncated {
        return Err(git_output_err("GitLab job log", &output.stderr));
    }
    let loaded_bytes = bytes.len() as u64;
    let content = sanitize_job_trace(&String::from_utf8_lossy(&bytes));
    Ok(GitlabJobTrace {
        content,
        truncated: range_truncated || stream_truncated,
        loaded_bytes,
    })
}

pub fn retry_job(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    job_id: u64,
    login: Option<&str>,
) -> Result<GitlabPipelineJob, String> {
    let auth = resolve_auth_context(host, login)?;
    let encoded_project = encode_percent(&format!("{namespace}/{repo}"));
    let endpoint = format!("projects/{encoded_project}/jobs/{job_id}/retry");
    let glab = resolve_cli_binary("glab")?;
    let mut command = Command::new(glab);
    command
        .current_dir(root)
        .args(["api", "--hostname", host, "--method", "POST", &endpoint]);
    if let Some(auth) = auth.as_ref() {
        command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let output = command.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(git_output_err("GitLab job retry", &output.stderr));
    }
    serde_json::from_slice::<GitlabPipelineJob>(&output.stdout)
        .map_err(|error| format!("Failed to decode retried GitLab job: {error}"))
}

fn sanitize_job_trace(raw: &str) -> String {
    #[derive(Clone, Copy)]
    enum EscapeState {
        Normal,
        Escape,
        Csi,
        Osc,
        OscEscape,
    }

    let mut state = EscapeState::Normal;
    let mut cleaned = String::with_capacity(raw.len());
    for character in raw.chars() {
        state = match state {
            EscapeState::Normal => match character {
                '\u{1b}' => EscapeState::Escape,
                '\r' => EscapeState::Normal,
                '\n' | '\t' => {
                    cleaned.push(character);
                    EscapeState::Normal
                }
                value if !value.is_control() => {
                    cleaned.push(value);
                    EscapeState::Normal
                }
                _ => EscapeState::Normal,
            },
            EscapeState::Escape => match character {
                '[' => EscapeState::Csi,
                ']' => EscapeState::Osc,
                _ => EscapeState::Normal,
            },
            EscapeState::Csi => {
                if ('@'..='~').contains(&character) {
                    EscapeState::Normal
                } else {
                    EscapeState::Csi
                }
            }
            EscapeState::Osc => match character {
                '\u{7}' => EscapeState::Normal,
                '\u{1b}' => EscapeState::OscEscape,
                _ => EscapeState::Osc,
            },
            EscapeState::OscEscape => {
                if character == '\\' {
                    EscapeState::Normal
                } else {
                    EscapeState::Osc
                }
            }
        };
    }

    cleaned
        .lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            !trimmed.starts_with("section_start:") && !trimmed.starts_with("section_end:")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn map_state(state: Option<&str>) -> Option<String> {
    match state {
        Some("opened") | Some("open") => Some("open".to_string()),
        Some("closed") => Some("closed".to_string()),
        Some("merged") => Some("merged".to_string()),
        _ => None,
    }
}

pub fn map_mergeable(raw_mr: &Value) -> Option<String> {
    if raw_mr
        .get("has_conflicts")
        .and_then(|value| value.as_bool())
        .unwrap_or(false)
    {
        return Some("CONFLICTING".to_string());
    }

    let status = raw_mr
        .get("detailed_merge_status")
        .and_then(|value| value.as_str())
        .or_else(|| raw_mr.get("merge_status").and_then(|value| value.as_str()))?;
    match status {
        "can_be_merged" | "mergeable" => Some("MERGEABLE".to_string()),
        "checking" | "unchecked" | "ci_must_pass" | "not_open" => Some("UNKNOWN".to_string()),
        value if value.contains("conflict") => Some("CONFLICTING".to_string()),
        _ => None,
    }
}

pub fn view_change_request_web(
    root: &str,
    host: &str,
    login: Option<&str>,
) -> Result<(), String> {
    let glab = resolve_cli_binary("glab")?;
    let auth = resolve_auth_context(host, login)?;
    let mut output = Command::new(glab);
    output.current_dir(root);
    if let Some(auth) = auth.as_ref() {
        output.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let output = output
        .args(["mr", "view", "--web"])
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "glab mr view failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}

pub fn view_change_request_number_web(
    root: &str,
    host: &str,
    number: u32,
    login: Option<&str>,
) -> Result<(), String> {
    let glab = resolve_cli_binary("glab")?;
    let auth = resolve_auth_context(host, login)?;
    let mut command = Command::new(glab);
    command.current_dir(root);
    if let Some(auth) = auth.as_ref() {
        command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let number = number.to_string();
    let output = command
        .args(["mr", "view", &number, "--web"])
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    Err(git_output_err("glab mr view --web", &output.stderr))
}

pub fn merge_change_request(
    root: &str,
    branch: &str,
    target: &WorkspaceForgeTarget,
    login: Option<&str>,
) -> Result<(), String> {
    let auth = resolve_auth_context(&target.remote.host, login)?;
    let Some(raw_mr) = resolve_change_request_json(root, branch, target, login)? else {
        return Err("No open merge request found for the current branch.".to_string());
    };
    let iid = raw_mr
        .get("iid")
        .and_then(|value| value.as_i64())
        .ok_or_else(|| "Unable to resolve GitLab merge request id.".to_string())?;
    let project_path = format!("{}/{}", target.remote.namespace, target.remote.repo);
    let endpoint = format!(
        "projects/{}/merge_requests/{iid}/merge",
        encode_percent(&project_path),
    );
    let output = {
        let glab = resolve_cli_binary("glab")?;
        let mut command = Command::new(glab);
        command.current_dir(root).args([
            "api",
            "--hostname",
            &target.remote.host,
            "--method",
            "PUT",
            endpoint.as_str(),
        ]);
        if let Some(auth) = auth.as_ref() {
            command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
        }
        command.output().map_err(|error| error.to_string())?
    };
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "glab mr merge failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}

pub fn create_change_request(
    root: &str,
    base_branch: &str,
    head_branch: &str,
    title: Option<&str>,
    body: Option<&str>,
    draft: bool,
    host: &str,
    login: Option<&str>,
) -> Result<(), String> {
    let glab = resolve_cli_binary("glab")?;
    let auth = resolve_auth_context(host, login)?;
    let title = match title.map(str::trim).filter(|title| !title.is_empty()) {
        Some(title) => title.to_string(),
        None => last_commit_title(root)?,
    };
    let mut output = Command::new(&glab);
    output.current_dir(root);
    output.stdin(Stdio::null());
    if let Some(auth) = auth.as_ref() {
        output.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let output = output.args([
        "mr",
        "create",
        "--fill",
        "--source-branch",
        head_branch,
        "--target-branch",
        base_branch,
        "--title",
        &title,
        "--yes",
    ]);
    if let Some(body) = body.map(str::trim).filter(|body| !body.is_empty()) {
        output.args(["--description", body]);
    }
    if draft {
        output.arg("--draft");
    }
    let output = output.output().map_err(|e| e.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let draft_flag_unsupported = draft
        && [
            "unknown flag",
            "unknown option",
            "flag provided but not defined",
        ]
        .iter()
        .any(|marker| stderr.to_lowercase().contains(marker));
    if draft_flag_unsupported {
        let fallback_title = if title.to_lowercase().starts_with("draft:") {
            title.clone()
        } else {
            format!("Draft: {title}")
        };
        let mut fallback = Command::new(&glab);
        fallback.current_dir(root).stdin(Stdio::null()).args([
            "mr",
            "create",
            "--fill",
            "--source-branch",
            head_branch,
            "--target-branch",
            base_branch,
            "--title",
            &fallback_title,
            "--yes",
        ]);
        if let Some(auth) = auth.as_ref() {
            fallback.envs(auth.envs.iter().map(|(key, value)| (key, value)));
        }
        if let Some(body) = body.map(str::trim).filter(|body| !body.is_empty()) {
            fallback.args(["--description", body]);
        }
        let fallback_output = fallback.output().map_err(|e| e.to_string())?;
        if fallback_output.status.success() {
            return Ok(());
        }
        return Err(format!(
            "glab mr create failed: {}",
            String::from_utf8_lossy(&fallback_output.stderr).trim()
        ));
    }
    Err(format!("glab mr create failed: {stderr}"))
}

fn run_hub_glab_json(
    root: &str,
    host: &str,
    login: Option<&str>,
    args: &[&str],
) -> Result<Value, String> {
    let auth = resolve_auth_context(host, login)?;
    let glab = resolve_cli_binary("glab")?;
    let mut command = Command::new(glab);
    command
        .current_dir(root)
        .args(args)
        .arg("--hostname")
        .arg(host);
    if let Some(auth) = auth.as_ref() {
        command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let output = command.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "GitLab CLI request failed.".to_string()
        } else {
            stderr
        });
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("Failed to decode GitLab response: {error}"))
}

pub fn list_merge_requests_json(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    login: Option<&str>,
) -> Result<Value, String> {
    let project_path = format!("{namespace}/{repo}");
    let endpoint = format!(
        "projects/{}/merge_requests?state=opened&scope=all&order_by=updated_at&sort=desc&per_page=100",
        encode_percent(&project_path)
    );
    run_hub_glab_json(root, host, login, &["api", &endpoint])
}

pub fn merge_request_detail_json(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    number: u32,
    login: Option<&str>,
) -> Result<Value, String> {
    let project_path = format!("{namespace}/{repo}");
    let project = encode_percent(&project_path);
    let detail_endpoint = format!("projects/{project}/merge_requests/{number}");
    let notes_endpoint = format!("projects/{project}/merge_requests/{number}/notes?per_page=100");
    let pipelines_endpoint =
        format!("projects/{project}/merge_requests/{number}/pipelines?per_page=100");
    let detail = run_hub_glab_json(root, host, login, &["api", &detail_endpoint])?;
    let notes = run_hub_glab_json(root, host, login, &["api", &notes_endpoint])
        .unwrap_or_else(|_| Value::Array(Vec::new()));
    let pipelines = run_hub_glab_json(root, host, login, &["api", &pipelines_endpoint])
        .unwrap_or_else(|_| Value::Array(Vec::new()));
    Ok(serde_json::json!({
        "detail": detail,
        "comments": notes,
        "pipelines": pipelines,
    }))
}

pub fn merge_request_changes_json(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    number: u32,
    login: Option<&str>,
) -> Result<Value, String> {
    let project_path = format!("{namespace}/{repo}");
    let endpoint = format!(
        "projects/{}/merge_requests/{number}/changes",
        encode_percent(&project_path)
    );
    run_hub_glab_json(root, host, login, &["api", &endpoint])
}

#[allow(clippy::too_many_arguments)]
pub fn create_merge_request_discussion_json(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    number: u32,
    body: &str,
    old_path: &str,
    new_path: &str,
    line: u32,
    side: &str,
    base_sha: &str,
    start_sha: &str,
    head_sha: &str,
    login: Option<&str>,
) -> Result<Value, String> {
    let project_path = format!("{namespace}/{repo}");
    let endpoint = format!(
        "projects/{}/merge_requests/{number}/discussions",
        encode_percent(&project_path)
    );
    let line_field = if side.eq_ignore_ascii_case("left") {
        format!("position[old_line]={line}")
    } else {
        format!("position[new_line]={line}")
    };
    run_hub_glab_json(
        root,
        host,
        login,
        &[
            "api",
            "--method",
            "POST",
            &endpoint,
            "--raw-field",
            &format!("body={body}"),
            "--raw-field",
            "position[position_type]=text",
            "--raw-field",
            &format!("position[base_sha]={base_sha}"),
            "--raw-field",
            &format!("position[start_sha]={start_sha}"),
            "--raw-field",
            &format!("position[head_sha]={head_sha}"),
            "--raw-field",
            &format!("position[old_path]={old_path}"),
            "--raw-field",
            &format!("position[new_path]={new_path}"),
            "--raw-field",
            &line_field,
        ],
    )
}

pub fn approve_merge_request_json(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    number: u32,
    login: Option<&str>,
) -> Result<Value, String> {
    let project_path = format!("{namespace}/{repo}");
    let endpoint = format!(
        "projects/{}/merge_requests/{number}/approve",
        encode_percent(&project_path)
    );
    run_hub_glab_json(root, host, login, &["api", "--method", "POST", &endpoint])
}

pub fn create_merge_request_comment_json(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    number: u32,
    body: &str,
    login: Option<&str>,
) -> Result<Value, String> {
    let project_path = format!("{namespace}/{repo}");
    let endpoint = format!(
        "projects/{}/merge_requests/{number}/notes",
        encode_percent(&project_path)
    );
    run_hub_glab_json(
        root,
        host,
        login,
        &[
            "api",
            "--method",
            "POST",
            &endpoint,
            "--raw-field",
            &format!("body={body}"),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::{
        extract_glab_token, list_pipeline_jobs, load_merge_request_review,
        parse_glab_authenticated_hosts, parse_glab_logged_in_pairs, parse_project_push_permission,
        pipeline_by_id, read_job_trace, resolve_project_json, retry_job, sanitize_job_trace,
        GitlabJobArtifact, GitlabPipelineJob, JOB_TRACE_LIMIT_BYTES,
    };

    use crate::forge::accounts::RepoAccess;
    use std::env;

    struct GitlabSmokeFixture {
        root: String,
        host: String,
        namespace: String,
        repo: String,
        login: Option<String>,
    }

    impl GitlabSmokeFixture {
        fn from_env() -> Self {
            let repository = required_smoke_env("DCC_SMOKE_GITLAB_REPOSITORY");
            let (namespace, repo) = repository.rsplit_once('/').unwrap_or_else(|| {
                panic!("DCC_SMOKE_GITLAB_REPOSITORY must use namespace/repository")
            });
            Self {
                root: env::current_dir()
                    .expect("resolve current directory")
                    .to_string_lossy()
                    .to_string(),
                host: optional_smoke_env("DCC_SMOKE_GITLAB_HOST")
                    .unwrap_or_else(|| "gitlab.com".to_string()),
                namespace: namespace.to_string(),
                repo: repo.to_string(),
                login: optional_smoke_env("DCC_SMOKE_GITLAB_LOGIN"),
            }
        }

        fn merge_request_iid(&self) -> u32 {
            required_smoke_env("DCC_SMOKE_GITLAB_MR_IID")
                .parse()
                .expect("DCC_SMOKE_GITLAB_MR_IID must be a positive integer")
        }

        fn pipeline_id(&self) -> u64 {
            required_smoke_env("DCC_SMOKE_GITLAB_PIPELINE_ID")
                .parse()
                .expect("DCC_SMOKE_GITLAB_PIPELINE_ID must be a positive integer")
        }
    }

    fn required_smoke_env(name: &str) -> String {
        optional_smoke_env(name).unwrap_or_else(|| panic!("{name} is required for this smoke test"))
    }

    fn optional_smoke_env(name: &str) -> Option<String> {
        env::var(name)
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    }

    fn load_smoke_review(fixture: &GitlabSmokeFixture) -> super::GitlabMergeRequestReview {
        load_merge_request_review(
            &fixture.root,
            &fixture.host,
            &fixture.namespace,
            &fixture.repo,
            fixture.merge_request_iid(),
            fixture.login.as_deref(),
        )
        .expect("load GitLab merge request through the DCC adapter")
    }

    fn assert_open_smoke_review(review: &super::GitlabMergeRequestReview) {
        assert_eq!(
            review
                .detail
                .get("state")
                .and_then(serde_json::Value::as_str),
            Some("opened"),
            "the configured merge request is not open"
        );
    }

    #[test]
    fn parses_gitlab_logged_in_pairs() {
        let output = "gitlab.com\n  ✓ Logged in to gitlab.com as octo (/path/to/config)\n";
        assert_eq!(
            parse_glab_logged_in_pairs(output),
            vec![("gitlab.com".to_string(), "octo".to_string())]
        );
    }

    #[test]
    fn parses_gitlab_authenticated_hosts() {
        let output = "\
gitlab.com\n  ✓ Logged in to gitlab.com as octo (/path/to/config)\n\
self.gitlab.example.com\n  ✓ Logged in to self.gitlab.example.com as team-user (/path/to/config)\n";
        assert_eq!(
            parse_glab_authenticated_hosts(output),
            vec![
                "gitlab.com".to_string(),
                "self.gitlab.example.com".to_string()
            ]
        );
    }

    #[test]
    fn extracts_token_from_glab_status_line_with_success_marker() {
        let output = "gitlab.com\n  ✓ Token: glpat-real-token\n";
        assert_eq!(
            extract_glab_token(output),
            Some("glpat-real-token".to_string())
        );
    }

    #[test]
    fn extracts_token_from_glab_token_found_line() {
        let output = "gitlab.com\n  ✓ Token found: glpat-real-token\n";
        assert_eq!(
            extract_glab_token(output),
            Some("glpat-real-token".to_string())
        );
    }

    #[test]
    fn ignores_masked_glab_token_status_line() {
        let output = "gitlab.com\n  ✓ Token: **************************\n";
        assert_eq!(extract_glab_token(output), None);
    }

    #[test]
    fn parses_project_push_permission_push_for_developer() {
        let payload =
            br#"{"permissions":{"project_access":{"access_level":30},"group_access":null}}"#;
        assert_eq!(
            parse_project_push_permission(payload).unwrap(),
            RepoAccess::Push
        );
    }

    #[test]
    fn parses_project_push_permission_probable_when_access_levels_missing() {
        let payload = br#"{"permissions":{"project_access":{"access_level":null},"group_access":{"access_level":null}}}"#;
        assert_eq!(
            parse_project_push_permission(payload).unwrap(),
            RepoAccess::Probable
        );
    }

    #[test]
    fn sanitizes_terminal_sequences_and_gitlab_section_markers() {
        let raw = "\u{1b}[31mfailed\u{1b}[0m\r\nsection_start:123:test\r\nrun tests\nsection_end:124:test\r\n";
        assert_eq!(sanitize_job_trace(raw), "failed\nrun tests");
    }

    #[test]
    fn resolves_trace_size_from_job_artifacts() {
        let job = GitlabPipelineJob {
            id: 1,
            name: "test".to_string(),
            stage: "verify".to_string(),
            status: "failed".to_string(),
            duration: None,
            queued_duration: None,
            web_url: None,
            allow_failure: Some(false),
            archived: Some(false),
            artifacts: vec![GitlabJobArtifact {
                file_type: Some("trace".to_string()),
                size: Some(42),
            }],
        };
        assert_eq!(job.trace_size(), Some(42));
    }

    #[test]
    #[ignore = "requires an authenticated glab CLI and an open GitLab MR fixture"]
    fn authenticated_smoke_gitlab_open_merge_request() {
        let fixture = GitlabSmokeFixture::from_env();
        let review = load_smoke_review(&fixture);
        assert_open_smoke_review(&review);
        assert!(review
            .detail
            .get("sha")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|sha| !sha.is_empty()));
        assert!(review.approvals.is_some());
    }

    #[test]
    #[ignore = "requires an authenticated glab CLI and an open cross-project MR fixture"]
    fn authenticated_smoke_gitlab_fork_merge_request() {
        let fixture = GitlabSmokeFixture::from_env();
        let review = load_smoke_review(&fixture);
        assert_open_smoke_review(&review);
        let source_project = review
            .detail
            .get("source_project_id")
            .and_then(serde_json::Value::as_u64)
            .expect("source_project_id");
        let target_project = review
            .detail
            .get("target_project_id")
            .and_then(serde_json::Value::as_u64)
            .expect("target_project_id");
        assert_ne!(
            source_project, target_project,
            "the configured MR is not a fork"
        );
        let source = resolve_project_json(
            &fixture.root,
            &fixture.host,
            source_project,
            fixture.login.as_deref(),
        )
        .expect("resolve fork project through the DCC adapter");
        assert!(source
            .get("path_with_namespace")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|path| !path.is_empty()));
        assert!(source
            .get("http_url_to_repo")
            .and_then(serde_json::Value::as_str)
            .or_else(|| {
                source
                    .get("ssh_url_to_repo")
                    .and_then(serde_json::Value::as_str)
            })
            .is_some_and(|url| !url.is_empty()));
    }

    #[test]
    #[ignore = "requires an authenticated glab CLI and an open MR with approval rules"]
    fn authenticated_smoke_gitlab_review_rules() {
        let fixture = GitlabSmokeFixture::from_env();
        let review = load_smoke_review(&fixture);
        assert_open_smoke_review(&review);
        let approvals = review.approvals.expect("GitLab approvals response");
        assert!(
            approvals.approvals_required.unwrap_or(0) > 0,
            "the configured MR has no approval requirement"
        );
        assert!(approvals.approvals_left.is_some());
    }

    #[test]
    #[ignore = "requires an authenticated glab CLI and a pipeline with retained jobs"]
    fn authenticated_smoke_gitlab_pipeline_job_log() {
        let fixture = GitlabSmokeFixture::from_env();
        let pipeline_id = fixture.pipeline_id();
        let pipeline = pipeline_by_id(
            &fixture.root,
            &fixture.host,
            &fixture.namespace,
            &fixture.repo,
            pipeline_id,
            fixture.login.as_deref(),
        )
        .expect("load GitLab pipeline through the DCC adapter");
        assert_eq!(pipeline.id, pipeline_id);
        assert!(!pipeline.sha.is_empty());

        let jobs = list_pipeline_jobs(
            &fixture.root,
            &fixture.host,
            &fixture.namespace,
            &fixture.repo,
            pipeline_id,
            fixture.login.as_deref(),
        )
        .expect("load GitLab pipeline jobs through the DCC adapter");
        assert!(
            !jobs.is_empty(),
            "the configured pipeline has no retained jobs"
        );
        let requested_job_id = optional_smoke_env("DCC_SMOKE_GITLAB_JOB_ID").map(|value| {
            value
                .parse::<u64>()
                .expect("DCC_SMOKE_GITLAB_JOB_ID must be a positive integer")
        });
        let job = match requested_job_id {
            Some(job_id) => jobs
                .iter()
                .find(|job| job.id == job_id)
                .expect("the exact configured job does not belong to the pipeline"),
            None => jobs
                .iter()
                .find(|job| job.is_retryable())
                .expect("no completed, non-archived job is available"),
        };
        assert!(job.is_retryable(), "the configured job is not retryable");
        let trace = read_job_trace(
            &fixture.root,
            &fixture.host,
            &fixture.namespace,
            &fixture.repo,
            job.id,
            job.trace_size(),
            fixture.login.as_deref(),
        )
        .expect("load GitLab job log through the DCC adapter");
        assert!(trace.loaded_bytes > 0, "the configured job log is empty");
        assert!(trace.loaded_bytes <= JOB_TRACE_LIMIT_BYTES as u64);
        assert!(!trace.content.contains('\u{1b}'));
        assert!(!trace.content.contains("section_start:"));
        assert!(!trace.content.contains("section_end:"));
    }

    #[test]
    #[ignore = "mutates GitLab by retrying the exact configured job"]
    fn authenticated_smoke_gitlab_job_retry() {
        assert_eq!(
            optional_smoke_env("DCC_SMOKE_GITLAB_ALLOW_RETRY").as_deref(),
            Some("retry-this-exact-job"),
            "set DCC_SMOKE_GITLAB_ALLOW_RETRY=retry-this-exact-job to confirm the mutation"
        );
        let fixture = GitlabSmokeFixture::from_env();
        let pipeline_id = fixture.pipeline_id();
        let job_id = required_smoke_env("DCC_SMOKE_GITLAB_JOB_ID")
            .parse::<u64>()
            .expect("DCC_SMOKE_GITLAB_JOB_ID must be a positive integer");
        let jobs = list_pipeline_jobs(
            &fixture.root,
            &fixture.host,
            &fixture.namespace,
            &fixture.repo,
            pipeline_id,
            fixture.login.as_deref(),
        )
        .expect("load GitLab pipeline jobs before retry");
        let job = jobs
            .iter()
            .find(|job| job.id == job_id)
            .expect("the exact configured job does not belong to the pipeline");
        assert!(job.is_retryable(), "the configured job is not retryable");

        let retried = retry_job(
            &fixture.root,
            &fixture.host,
            &fixture.namespace,
            &fixture.repo,
            job_id,
            fixture.login.as_deref(),
        )
        .expect("retry GitLab job through the DCC adapter");
        assert!(retried.id > 0);
        assert_ne!(retried.id, job_id);
    }
}

/// Project members who can be asked to review, filtered by `query` when given.
pub fn merge_request_reviewer_candidates_json(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    query: Option<&str>,
    login: Option<&str>,
) -> Result<Value, String> {
    let project_path = format!("{namespace}/{repo}");
    let mut endpoint = format!(
        "projects/{}/members/all?per_page=50",
        encode_percent(&project_path)
    );
    if let Some(query) = query.map(str::trim).filter(|value| !value.is_empty()) {
        endpoint.push_str("&query=");
        endpoint.push_str(&encode_percent(query));
    }
    run_hub_glab_json(root, host, login, &["api", &endpoint])
}

/// Looks up a GitLab user id by username (reviewers are set by id).
pub fn find_user_id_by_username(
    root: &str,
    host: &str,
    username: &str,
    login: Option<&str>,
) -> Result<Option<u64>, String> {
    let endpoint = format!("users?username={}", encode_percent(username));
    let users = run_hub_glab_json(root, host, login, &["api", &endpoint])?;
    Ok(users
        .as_array()
        .into_iter()
        .flatten()
        .find(|user| {
            user.get("username")
                .and_then(Value::as_str)
                .is_some_and(|value| value.eq_ignore_ascii_case(username))
        })
        .and_then(|user| user.get("id"))
        .and_then(Value::as_u64))
}

/// Replaces the merge request's reviewer list with `reviewer_ids`.
pub fn set_merge_request_reviewers_json(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    merge_request_iid: u32,
    reviewer_ids: &[u64],
    login: Option<&str>,
) -> Result<Value, String> {
    let project_path = format!("{namespace}/{repo}");
    let endpoint = format!(
        "projects/{}/merge_requests/{merge_request_iid}",
        encode_percent(&project_path),
    );
    let auth = resolve_auth_context(host, login)?;
    let glab = resolve_cli_binary("glab")?;
    let mut command = Command::new(glab);
    command
        .current_dir(root)
        .args([
            "api",
            "--method",
            "PUT",
            "-H",
            "Content-Type: application/json",
            &endpoint,
            "--input",
            "-",
            "--hostname",
            host,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(auth) = auth.as_ref() {
        command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let body = serde_json::to_vec(&serde_json::json!({ "reviewer_ids": reviewer_ids }))
        .map_err(|error| format!("Failed to encode GitLab request: {error}"))?;
    {
        use std::io::Write;
        child
            .stdin
            .take()
            .ok_or_else(|| "Failed to open GitLab request input.".to_string())?
            .write_all(&body)
            .map_err(|error| error.to_string())?;
    }
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "GitLab CLI request failed.".to_string()
        } else {
            stderr
        });
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("Failed to decode GitLab response: {error}"))
}

/// The merge request itself (author and current reviewers, among others).
pub fn merge_request_json(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    merge_request_iid: u32,
    login: Option<&str>,
) -> Result<Value, String> {
    let project_path = format!("{namespace}/{repo}");
    let endpoint = format!(
        "projects/{}/merge_requests/{merge_request_iid}",
        encode_percent(&project_path),
    );
    run_hub_glab_json(root, host, login, &["api", &endpoint])
}
