use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;

use crate::forge::accounts::{AuthCheck, ForgeCliAccountProfile, RepoAccess};
use crate::forge::{github_cli, resolve_cli_binary, run_forge_cli_command};
use crate::git::git_output_err;

#[derive(Debug, Clone)]
pub struct GithubCliAuthStatus {
    pub logins: Vec<String>,
    pub active_login: Option<String>,
}

#[derive(Clone)]
struct CachedGithubAuthStatus {
    status: GithubCliAuthStatus,
    cached_at: Instant,
}

/// The polls (pull requests, reviews, CI) ask several times a minute; a sign-in made
/// elsewhere shows within this.
const GITHUB_AUTH_STATUS_CACHE_TTL: Duration = Duration::from_secs(30);

static GITHUB_AUTH_STATUS_CACHE: LazyLock<
    Mutex<std::collections::HashMap<String, CachedGithubAuthStatus>>,
> = LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));

#[derive(Clone)]
struct CachedGithubProfile {
    profile: GithubUserProfile,
    cached_at: Instant,
}

static GITHUB_PROFILE_CACHE: LazyLock<
    Mutex<std::collections::HashMap<(String, String), CachedGithubProfile>>,
> = LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));

#[derive(Debug, Clone)]
pub struct GithubAuthContext {
    pub envs: Vec<(String, String)>,
    pub git_http_authorization: String,
}

#[derive(Debug, Clone, Deserialize)]
struct GithubUserProfile {
    login: Option<String>,
    name: Option<String>,
    avatar_url: Option<String>,
    email: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GithubReviewCommentUser {
    pub login: Option<String>,
    pub avatar_url: Option<String>,
    pub html_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GithubReviewComment {
    pub id: i64,
    pub in_reply_to_id: Option<i64>,
    pub path: String,
    pub body: Option<String>,
    pub diff_hunk: Option<String>,
    pub html_url: Option<String>,
    pub side: Option<String>,
    pub line: Option<i64>,
    pub start_line: Option<i64>,
    pub original_line: Option<i64>,
    pub original_start_line: Option<i64>,
    pub user: Option<GithubReviewCommentUser>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct GhAuthStatusResponse {
    hosts: std::collections::HashMap<String, Vec<GhHostStatusEntry>>,
}

#[derive(Debug, Clone, Deserialize)]
struct GhHostStatusEntry {
    state: Option<String>,
    login: Option<String>,
    active: Option<bool>,
}

/// `gh` calls a login that no longer works "error" or "refresh_expired"
/// ("failure" before that); a "timeout" says nothing about the login.
fn signed_in(entry: &GhHostStatusEntry) -> bool {
    matches!(entry.state.as_deref(), None | Some("success" | "timeout"))
}

fn parse_github_logins_for_host(stdout: &str, host: &str) -> Result<Vec<String>, String> {
    let parsed: GhAuthStatusResponse = serde_json::from_str(stdout)
        .map_err(|error| format!("Failed to decode `gh auth status --json hosts`: {error}"))?;
    Ok(parsed
        .hosts
        .get(host)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    let login = entry.login.as_deref()?.trim();
                    if login.is_empty() || !signed_in(entry) {
                        return None;
                    }
                    Some(login.to_string())
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default())
}

fn parse_github_authenticated_hosts(stdout: &str) -> Result<Vec<String>, String> {
    let parsed: GhAuthStatusResponse = serde_json::from_str(stdout)
        .map_err(|error| format!("Failed to decode `gh auth status --json hosts`: {error}"))?;
    let mut hosts = parsed
        .hosts
        .into_iter()
        .filter_map(|(host, entries)| {
            let authenticated = entries.iter().any(|entry| {
                signed_in(entry)
                    && entry
                        .login
                        .as_deref()
                        .map(str::trim)
                        .is_some_and(|login| !login.is_empty())
            });
            authenticated.then_some(host)
        })
        .collect::<Vec<_>>();
    hosts.sort();
    hosts.dedup();
    Ok(hosts)
}

fn parse_github_active_login_for_host(stdout: &str, host: &str) -> Result<Option<String>, String> {
    let parsed: GhAuthStatusResponse = serde_json::from_str(stdout)
        .map_err(|error| format!("Failed to decode `gh auth status --json hosts`: {error}"))?;
    let Some(entries) = parsed.hosts.get(host) else {
        return Ok(None);
    };

    let preferred = entries
        .iter()
        .find(|entry| entry.active.unwrap_or(false) && signed_in(entry))
        .and_then(|entry| entry.login.as_deref())
        .map(str::trim)
        .filter(|login| !login.is_empty())
        .map(ToString::to_string);

    if preferred.is_some() {
        return Ok(preferred);
    }

    Ok(entries
        .iter()
        .filter(|entry| signed_in(entry))
        .filter_map(|entry| entry.login.as_deref())
        .map(str::trim)
        .find(|login| !login.is_empty())
        .map(ToString::to_string))
}

fn looks_like_github_unauthenticated(message: &str) -> bool {
    let normalized = message.to_ascii_lowercase();
    normalized.contains("not logged in")
        || normalized.contains("not logged into")
        || normalized.contains("no active account")
        || normalized.contains("authenticate")
        || normalized.contains("gh auth login")
}

fn looks_like_github_missing_repo_access(message: &str) -> bool {
    let normalized = message.to_ascii_lowercase();
    normalized.contains("not found")
        || normalized.contains("http 404")
        || normalized.contains("http 403")
        || normalized.contains("forbidden")
        || normalized.contains("resource not accessible")
        || normalized.contains("sso")
}

fn trim_token(stdout: &[u8]) -> Option<String> {
    let token = String::from_utf8_lossy(stdout).trim().to_string();
    (!token.is_empty()).then_some(token)
}

fn github_http_username(login: Option<&str>) -> String {
    login
        .map(str::trim)
        .filter(|login| !login.is_empty())
        .unwrap_or("x-access-token")
        .to_string()
}

pub fn resolve_auth_context(
    host: &str,
    login: Option<&str>,
) -> Result<Option<GithubAuthContext>, String> {
    let requested_login = login.map(str::trim).filter(|login| !login.is_empty());
    if requested_login.is_none() {
        return Ok(None);
    }

    let status = auth_status(host)?;
    if let Some(login) = requested_login {
        if !status.logins.iter().any(|candidate| candidate == login) {
            return Err(format!(
                "GitHub CLI does not currently list `{login}` as authenticated for `{host}`."
            ));
        }
    }

    let gh = resolve_cli_binary("gh")?;
    let output = run_forge_cli_command(&gh, |command| {
        command.args(["auth", "token", "--hostname", host]);
        if let Some(login) = requested_login {
            command.args(["--user", login]);
        }
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "Failed to resolve GitHub CLI token for the selected account.".to_string()
        } else {
            stderr
        });
    }

    let Some(token) = trim_token(&output.stdout) else {
        return Err("GitHub CLI returned an empty token for the selected account.".to_string());
    };
    let auth = format!("{}:{}", github_http_username(requested_login), token);
    Ok(Some(GithubAuthContext {
        envs: vec![
            ("GH_HOST".to_string(), host.to_string()),
            ("GH_TOKEN".to_string(), token.clone()),
            ("GITHUB_TOKEN".to_string(), token.clone()),
            ("GH_ENTERPRISE_TOKEN".to_string(), token.clone()),
            ("GITHUB_ENTERPRISE_TOKEN".to_string(), token.clone()),
        ],
        git_http_authorization: auth,
    }))
}

/// The token `gh` keeps for an account, without asking GitHub anything. One
/// that renews itself may be renewed by this, and stopping `gh` in the middle
/// of that loses the login: it gets the time it needs.
pub fn stored_token(host: &str, login: &str) -> Result<String, String> {
    let gh = resolve_cli_binary("gh")?;
    let output = crate::process::run_command_with_timeout(
        &gh,
        |command| {
            command.args(["auth", "token", "--hostname", host, "--user", login]);
        },
        Duration::from_secs(60),
    )?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    trim_token(&output.stdout)
        .ok_or_else(|| "GitHub CLI returned an empty token for the selected account.".to_string())
}

pub fn auth_status(host: &str) -> Result<GithubCliAuthStatus, String> {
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
    crate::forge::HostsCache::new(GITHUB_AUTH_STATUS_CACHE_TTL);

pub fn list_authenticated_hosts(force_refresh: bool) -> Result<Vec<String>, String> {
    AUTHENTICATED_HOSTS.get_or(force_refresh, || read_authenticated_hosts(force_refresh))
}

fn read_authenticated_hosts(force_refresh: bool) -> Result<Vec<String>, String> {
    let gh = resolve_cli_binary("gh")?;
    let answer = github_cli::auth_status(&gh, None)?;
    if !answer.ok {
        if looks_like_github_unauthenticated(&answer.said) {
            return Ok(Vec::new());
        }

        let trimmed = answer.said.trim();
        return Err(if trimmed.is_empty() {
            "GitHub CLI authentication failed.".to_string()
        } else {
            trimmed.to_string()
        });
    }

    let hosts = parse_github_authenticated_hosts(&answer.hosts)?;
    if force_refresh {
        for host in &hosts {
            auth_status_cache::invalidate(host);
            profile_cache::invalidate_host(host);
        }
    }
    Ok(hosts)
}

pub fn auth_status_with_options(
    host: &str,
    force_refresh: bool,
) -> Result<GithubCliAuthStatus, String> {
    if !force_refresh {
        if let Some(cached) = auth_status_cache::get(host) {
            return Ok(cached);
        }
    } else {
        auth_status_cache::invalidate(host);
    }

    let gh = resolve_cli_binary("gh")?;
    let answer = github_cli::auth_status(&gh, Some(host))?;
    if !answer.ok {
        if looks_like_github_unauthenticated(&answer.said) {
            let status = GithubCliAuthStatus {
                logins: Vec::new(),
                active_login: None,
            };
            auth_status_cache::put(host, status.clone());
            return Ok(status);
        }

        let trimmed = answer.said.trim();
        return Err(if trimmed.is_empty() {
            "GitHub CLI authentication failed.".to_string()
        } else {
            trimmed.to_string()
        });
    }

    let status = GithubCliAuthStatus {
        logins: parse_github_logins_for_host(&answer.hosts, host)?,
        active_login: parse_github_active_login_for_host(&answer.hosts, host)?,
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
        profile_cache::invalidate_host(host);
    }

    let accounts = std::thread::scope(|scope| {
        let active_login = status.active_login.clone();
        let handles: Vec<_> = status
            .logins
            .iter()
            .map(|login| {
                let host = host.to_string();
                let login = login.clone();
                let active_login = active_login.clone();
                scope.spawn(move || {
                    let profile = fetch_github_profile(&host, &login).ok();
                    let resolved_login = profile
                        .as_ref()
                        .and_then(|profile| profile.login.clone())
                        .unwrap_or_else(|| login.clone());
                    ForgeCliAccountProfile {
                        login: resolved_login,
                        name: profile.as_ref().and_then(|profile| profile.name.clone()),
                        avatar_url: profile
                            .as_ref()
                            .and_then(|profile| profile.avatar_url.clone()),
                        email: profile.and_then(|profile| profile.email),
                        active: active_login.as_deref() == Some(login.as_str()),
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("github profile worker panicked"))
            .collect::<Vec<_>>()
    });

    Ok(accounts)
}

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
            if looks_like_github_unauthenticated(&error)
                || error.contains("does not currently list") =>
        {
            return Ok(RepoAccess::None);
        }
        Err(error) => return Err(error),
    };

    let path = format!("/repos/{owner}/{name}");
    let gh = resolve_cli_binary("gh")?;
    let output = run_forge_cli_command(&gh, |command| {
        command
            .args([
                "api",
                "--hostname",
                host,
                "-H",
                "Accept: application/vnd.github+json",
                path.as_str(),
            ])
            .envs(auth.envs.iter().map(|(key, value)| (key, value)));
    })?;
    if !output.status.success() {
        let detail = format!(
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        if looks_like_github_unauthenticated(&detail)
            || looks_like_github_missing_repo_access(&detail)
        {
            return Ok(RepoAccess::None);
        }
        return Err(detail.trim().to_string());
    }

    parse_repo_push_permission(&output.stdout)
}

pub fn list_pull_review_comments(
    host: &str,
    owner: &str,
    repo: &str,
    pull_number: u32,
    login: Option<&str>,
) -> Result<Vec<GithubReviewComment>, String> {
    let Some(auth) = resolve_auth_context(host, login)? else {
        return Err("GitHub CLI is not authenticated for this repository host.".to_string());
    };

    let path = format!("/repos/{owner}/{repo}/pulls/{pull_number}/comments");
    let gh = resolve_cli_binary("gh")?;
    let mut command = Command::new(gh);
    command
        .args([
            "api",
            "--hostname",
            host,
            "--paginate",
            "-H",
            "Accept: application/vnd.github+json",
            path.as_str(),
        ])
        .envs(auth.envs.iter().map(|(key, value)| (key, value)));
    let output = command.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        let detail = format!(
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let trimmed = detail.trim();
        return Err(if trimmed.is_empty() {
            "Failed to load GitHub pull request review comments.".to_string()
        } else {
            trimmed.to_string()
        });
    }

    let pages = github_cli::pages(&output.stdout)?
        .into_iter()
        .map(serde_json::from_value::<Vec<GithubReviewComment>>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Failed to decode GitHub review comments: {error}"))?;
    Ok(pages.into_iter().flatten().collect())
}

pub fn pull_request_review_threads_json(
    root: &str,
    host: &str,
    owner: &str,
    repo: &str,
    pull_number: u32,
    login: Option<&str>,
) -> Result<Value, String> {
    // `side` lives on the thread (`diffSide`); asking for it on a comment fails
    // the whole query.
    const QUERY: &str = r#"query($owner:String!,$repo:String!,$number:Int!,$endCursor:String){repository(owner:$owner,name:$repo){pullRequest(number:$number){reviewThreads(first:100,after:$endCursor){nodes{id isResolved isOutdated path line originalLine startLine originalStartLine diffSide comments(first:100){nodes{databaseId body createdAt updatedAt url diffHunk replyTo{databaseId} author{login avatarUrl url} path line originalLine}}}pageInfo{hasNextPage endCursor}}}}}"#;
    run_hub_gh_pages(
        root,
        host,
        login,
        &[
            "api",
            "graphql",
            "--hostname",
            host,
            "--paginate",
            "--raw-field",
            &format!("query={QUERY}"),
            "--raw-field",
            &format!("owner={owner}"),
            "--raw-field",
            &format!("repo={repo}"),
            "--field",
            &format!("number={pull_number}"),
        ],
    )
}

pub fn reply_to_pull_review_comment_json(
    root: &str,
    host: &str,
    owner: &str,
    repo: &str,
    pull_number: u32,
    comment_id: i64,
    body: &str,
    login: Option<&str>,
) -> Result<Value, String> {
    let endpoint =
        format!("/repos/{owner}/{repo}/pulls/{pull_number}/comments/{comment_id}/replies");
    run_hub_gh_json(
        root,
        host,
        login,
        &[
            "api",
            "--hostname",
            host,
            "--method",
            "POST",
            &endpoint,
            "--raw-field",
            &format!("body={body}"),
        ],
    )
}

pub fn set_pull_review_thread_resolved_json(
    root: &str,
    host: &str,
    thread_id: &str,
    resolved: bool,
    login: Option<&str>,
) -> Result<Value, String> {
    let mutation = if resolved {
        "mutation($threadId:ID!){resolveReviewThread(input:{threadId:$threadId}){thread{id isResolved}}}"
    } else {
        "mutation($threadId:ID!){unresolveReviewThread(input:{threadId:$threadId}){thread{id isResolved}}}"
    };
    run_hub_gh_json(
        root,
        host,
        login,
        &[
            "api",
            "graphql",
            "--hostname",
            host,
            "--raw-field",
            &format!("query={mutation}"),
            "--raw-field",
            &format!("threadId={thread_id}"),
        ],
    )
}

pub fn resolve_pull_review_state_json(
    root: &str,
    host: &str,
    owner: &str,
    repo: &str,
    pull_number: u32,
    login: Option<&str>,
) -> Result<Value, String> {
    let Some(auth) = resolve_auth_context(host, login)? else {
        return Err("GitHub CLI is not authenticated for this repository host.".to_string());
    };
    let fields = "number,url,state,isDraft,mergeable,mergeStateStatus,baseRefName,headRefName,headRefOid,reviewDecision,reviewRequests,latestReviews";
    let repository = format!("{owner}/{repo}");
    let gh = resolve_cli_binary("gh")?;
    let mut command = Command::new(gh);
    command
        .current_dir(root)
        .args([
            "pr",
            "view",
            &pull_number.to_string(),
            "--repo",
            &repository,
            "--json",
            fields,
        ])
        .envs(auth.envs.iter().map(|(key, value)| (key, value)));
    let output = command.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        let detail = format!(
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return Err(if detail.trim().is_empty() {
            "Failed to load GitHub pull request review state.".to_string()
        } else {
            detail.trim().to_string()
        });
    }
    serde_json::from_slice::<Value>(&output.stdout)
        .map_err(|error| format!("Failed to decode GitHub pull request review state: {error}"))
}

/// What `head_sha` has over the tip of the branch `base`, and what it misses.
pub fn compare_commits_json(
    host: &str,
    owner: &str,
    repo: &str,
    base: &str,
    head_sha: &str,
    login: Option<&str>,
) -> Result<Value, String> {
    let Some(auth) = resolve_auth_context(host, login)? else {
        return Err("GitHub CLI is not authenticated for this repository host.".to_string());
    };
    let base = super::github_read::encode(base);
    let endpoint = format!("/repos/{owner}/{repo}/compare/{base}...{head_sha}");
    let gh = resolve_cli_binary("gh")?;
    let mut command = Command::new(gh);
    command
        .args([
            "api",
            "--hostname",
            host,
            "-H",
            "Accept: application/vnd.github+json",
            &endpoint,
        ])
        .envs(auth.envs.iter().map(|(key, value)| (key, value)));
    let output = command.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(git_output_err("GitHub compare commits", &output.stderr));
    }
    serde_json::from_slice::<Value>(&output.stdout)
        .map_err(|error| format!("Failed to decode GitHub commit comparison: {error}"))
}

fn fetch_github_profile(host: &str, login: &str) -> Result<GithubUserProfile, String> {
    if let Some(cached) = profile_cache::get(host, login) {
        return Ok(cached);
    }

    let Some(auth) = resolve_auth_context(host, Some(login))? else {
        return Err(format!(
            "GitHub CLI could not resolve auth context for `{login}` on `{host}`."
        ));
    };

    let gh = resolve_cli_binary("gh")?;
    let output = run_forge_cli_command(&gh, |command| {
        command
            .args(["api", "--hostname", host, "/user"])
            .envs(auth.envs.iter().map(|(key, value)| (key, value)));
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("`gh api /user` failed for `{login}`.")
        } else {
            stderr
        });
    }

    let profile: GithubUserProfile =
        serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())?;
    profile_cache::put(host, login, profile.clone());
    Ok(profile)
}

fn parse_repo_push_permission(stdout: &[u8]) -> Result<RepoAccess, String> {
    let parsed: GithubRepoPermissionsResponse =
        serde_json::from_slice(stdout).map_err(|error| error.to_string())?;
    Ok(match parsed.permissions {
        Some(permissions) if permissions.push => RepoAccess::Push,
        Some(_) => RepoAccess::None,
        None => RepoAccess::Probable,
    })
}

#[derive(Debug, Deserialize)]
struct GithubRepoPermissionsResponse {
    permissions: Option<GithubRepoPermissions>,
}

#[derive(Debug, Deserialize)]
struct GithubRepoPermissions {
    push: bool,
}

mod auth_status_cache {
    use super::*;

    pub(super) fn get(host: &str) -> Option<GithubCliAuthStatus> {
        let mut cache = GITHUB_AUTH_STATUS_CACHE.lock().ok()?;
        let fresh = cache
            .get(host)
            .filter(|entry| entry.cached_at.elapsed() < GITHUB_AUTH_STATUS_CACHE_TTL)
            .map(|entry| entry.status.clone());
        if fresh.is_some() {
            return fresh;
        }
        cache.remove(host);
        None
    }

    pub(super) fn put(host: &str, status: GithubCliAuthStatus) {
        let Ok(mut cache) = GITHUB_AUTH_STATUS_CACHE.lock() else {
            return;
        };
        cache.insert(
            host.to_string(),
            CachedGithubAuthStatus {
                status,
                cached_at: Instant::now(),
            },
        );
    }

    pub(super) fn invalidate(host: &str) {
        let Ok(mut cache) = GITHUB_AUTH_STATUS_CACHE.lock() else {
            return;
        };
        cache.remove(host);
    }
}

mod profile_cache {
    use super::*;

    const TTL: Duration = Duration::from_secs(30);

    fn key(host: &str, login: &str) -> (String, String) {
        (host.to_string(), login.to_string())
    }

    pub(super) fn get(host: &str, login: &str) -> Option<GithubUserProfile> {
        let mut cache = GITHUB_PROFILE_CACHE.lock().ok()?;
        let cache_key = key(host, login);
        let fresh = cache
            .get(&cache_key)
            .filter(|entry| entry.cached_at.elapsed() < TTL)
            .map(|entry| entry.profile.clone());
        if fresh.is_some() {
            return fresh;
        }
        cache.remove(&cache_key);
        None
    }

    pub(super) fn put(host: &str, login: &str, profile: GithubUserProfile) {
        let Ok(mut cache) = GITHUB_PROFILE_CACHE.lock() else {
            return;
        };
        cache.insert(
            key(host, login),
            CachedGithubProfile {
                profile,
                cached_at: Instant::now(),
            },
        );
    }

    pub(super) fn invalidate_host(host: &str) {
        let Ok(mut cache) = GITHUB_PROFILE_CACHE.lock() else {
            return;
        };
        cache.retain(|(entry_host, _), _| entry_host != host);
    }
}

pub fn resolve_change_request_json(
    root: &str,
    host: &str,
    branch_hints: &[String],
    head_sha: Option<&str>,
    login: Option<&str>,
) -> Result<Option<Value>, String> {
    let gh = match resolve_cli_binary("gh") {
        Ok(path) => path,
        Err(_) => return Ok(None),
    };
    let auth = resolve_auth_context(host, login)?;

    let json_fields = "number,title,url,state,mergeable,mergeStateStatus,isDraft,headRefName,headRefOid,baseRefName,mergedAt";
    // The one pull request viewed also says which checks failed, so a
    // check still running is not taken for a failure; the list fallback
    // keeps without it (it would read every pull request's checks).
    let view_fields = format!("{json_fields},statusCheckRollup");

    let mut view_output = Command::new(&gh);
    view_output.current_dir(root);
    if let Some(auth) = auth.as_ref() {
        view_output.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let view_output = view_output
        .args(["pr", "view", "--json", &view_fields])
        .output();
    if let Ok(output) = view_output {
        if output.status.success() {
            if let Ok(pr) = serde_json::from_slice::<Value>(&output.stdout) {
                if pr.is_object() && !pr.as_object().map_or(true, |o| o.is_empty()) {
                    return Ok(Some(pr));
                }
            }
        }
    }

    for hint in branch_hints {
        let mut output = Command::new(&gh);
        output.current_dir(root);
        if let Some(auth) = auth.as_ref() {
            output.envs(auth.envs.iter().map(|(key, value)| (key, value)));
        }
        let output = output
            .args(["pr", "view", hint, "--json", &view_fields])
            .output();
        if let Ok(output) = output {
            if output.status.success() {
                if let Ok(pr) = serde_json::from_slice::<Value>(&output.stdout) {
                    if pr.is_object() && !pr.as_object().map_or(true, |o| o.is_empty()) {
                        return Ok(Some(pr));
                    }
                }
            }
        }
    }

    let mut output = Command::new(&gh);
    output.current_dir(root);
    if let Some(auth) = auth.as_ref() {
        output.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let output = output
        .args(["pr", "list", "--state", "all", "--json", json_fields])
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Ok(None);
    }

    let parsed: Value = serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
    let Some(items) = parsed.as_array() else {
        return Ok(None);
    };
    let pr = items.iter().find(|item| {
        let matches_branch = item
            .get("headRefName")
            .and_then(|value| value.as_str())
            .map(|value| branch_hints.iter().any(|hint| hint == value))
            .unwrap_or(false);
        let matches_sha = head_sha
            .and_then(|sha| {
                item.get("headRefOid")
                    .and_then(|value| value.as_str())
                    .map(|value| value == sha)
            })
            .unwrap_or(false);
        matches_branch || matches_sha
    });
    Ok(pr.cloned())
}

pub fn resolve_change_request_url_json(
    root: &str,
    host: &str,
    url: &str,
    login: Option<&str>,
) -> Result<Value, String> {
    let gh = resolve_cli_binary("gh")?;
    let auth = resolve_auth_context(host, login)?;
    let json_fields = "number,title,url,state,isDraft,headRefName,headRefOid,headRepositoryOwner,headRepository,baseRefName,author";
    let mut command = Command::new(gh);
    command.current_dir(root);
    if let Some(auth) = auth.as_ref() {
        command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let output = command
        .args(["pr", "view", url, "--json", json_fields])
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(git_output_err("gh pr view", &output.stderr));
    }
    serde_json::from_slice::<Value>(&output.stdout)
        .map_err(|error| format!("Failed to decode GitHub pull request: {error}"))
}

pub fn view_change_request_web(
    root: &str,
    host: &str,
    login: Option<&str>,
) -> Result<(), String> {
    let gh = resolve_cli_binary("gh")?;
    let auth = resolve_auth_context(host, login)?;
    let mut output = Command::new(gh);
    output.current_dir(root);
    if let Some(auth) = auth.as_ref() {
        output.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let output = output
        .args(["pr", "view", "--web"])
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "gh pr view failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}

pub fn view_change_request_url_web(
    root: &str,
    host: &str,
    url: &str,
    login: Option<&str>,
) -> Result<(), String> {
    let gh = resolve_cli_binary("gh")?;
    let auth = resolve_auth_context(host, login)?;
    let mut command = Command::new(gh);
    command.current_dir(root);
    if let Some(auth) = auth.as_ref() {
        command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let output = command
        .args(["pr", "view", url, "--web"])
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    Err(git_output_err("gh pr view --web", &output.stderr))
}

pub fn merge_change_request(
    root: &str,
    host: &str,
    login: Option<&str>,
) -> Result<(), String> {
    let gh = resolve_cli_binary("gh")?;
    let auth = resolve_auth_context(host, login)?;
    let mut output = Command::new(gh);
    output.current_dir(root);
    if let Some(auth) = auth.as_ref() {
        output.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let output = output
        .args(["pr", "merge", "--merge"])
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "gh pr merge failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}

pub fn merge_change_request_url(
    root: &str,
    host: &str,
    url: &str,
    login: Option<&str>,
) -> Result<(), String> {
    let gh = resolve_cli_binary("gh")?;
    let auth = resolve_auth_context(host, login)?;
    let mut command = Command::new(gh);
    command.current_dir(root);
    if let Some(auth) = auth.as_ref() {
        command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let output = command
        .args(["pr", "merge", url, "--merge"])
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    Err(git_output_err("gh pr merge", &output.stderr))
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
    let gh = resolve_cli_binary("gh")?;
    let auth = resolve_auth_context(host, login)?;
    let mut output = Command::new(gh);
    output.current_dir(root);
    if let Some(auth) = auth.as_ref() {
        output.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    output.args([
        "pr",
        "create",
        "--fill",
        "--base",
        base_branch,
        "--head",
        head_branch,
        "--assignee",
        "@me",
    ]);
    if let Some(title) = title.map(str::trim).filter(|title| !title.is_empty()) {
        output.args(["--title", title]);
    }
    if let Some(body) = body.map(str::trim).filter(|body| !body.is_empty()) {
        output.args(["--body", body]);
    }
    if draft {
        output.arg("--draft");
    }
    let output = output.output().map_err(|e| e.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "gh pr create failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}

/// The open pull requests the account reviewed, across every repository, in
/// one search (the hub's "since your review"): each with the account's
/// reviews, its last 100 commits and last 50 comments. `viewer` names whose.
/// `failing`, in the same call, is the account's own open pull requests whose
/// checks fail, with the commit they fail on (the Reviewer's CI trigger);
/// `mine` is its open pull requests with their latest reviews and comments
/// (the Reviewer's review trigger); `requested` the open pull requests that
/// ask for the account's review and `issues` the open issues assigned to it
/// (the agents' check-in); `merged` its pull requests merged last (what a
/// task became), all in the same call.
const REVIEWED_QUERY: &str = "query { viewer { login } search(query: \"is:pr is:open reviewed-by:@me archived:false\", type: ISSUE, first: 50) { nodes { ... on PullRequest { url number title repository { nameWithOwner } author { login } latestReviews(first: 30) { nodes { author { login } state submittedAt } } commits(last: 100) { nodes { commit { committedDate } } } comments(last: 50) { nodes { author { login } createdAt } } } } } failing: search(query: \"is:pr is:open author:@me status:failure archived:false\", type: ISSUE, first: 30) { nodes { ... on PullRequest { url number title headRefName repository { nameWithOwner } commits(last: 1) { nodes { commit { oid } } } } } } mine: search(query: \"is:pr is:open author:@me archived:false\", type: ISSUE, first: 30) { nodes { ... on PullRequest { url number title headRefName repository { nameWithOwner } reviews(last: 10) { nodes { author { __typename login } state submittedAt } } comments(last: 10) { nodes { author { __typename login } createdAt } } } } } requested: search(query: \"is:pr is:open review-requested:@me archived:false\", type: ISSUE, first: 30) { nodes { ... on PullRequest { url number title repository { nameWithOwner } author { login } updatedAt } } } issues: search(query: \"is:issue is:open assignee:@me archived:false\", type: ISSUE, first: 30) { nodes { ... on Issue { url number title repository { nameWithOwner } updatedAt } } } merged: search(query: \"is:pr is:merged author:@me archived:false sort:updated-desc\", type: ISSUE, first: 20) { nodes { ... on PullRequest { url number title headRefName mergedAt repository { nameWithOwner } } } } }";

/// One `gh` for every repository; `login` only for an account that is not
/// the CLI's active one (it costs two more calls for its token).
pub fn reviewed_pull_requests_json(host: &str, login: Option<&str>) -> Result<Value, String> {
    let query = format!("query={REVIEWED_QUERY}");
    run_hub_gh_json(
        &std::env::temp_dir().to_string_lossy(),
        host,
        login,
        &["api", "graphql", "--hostname", host, "-f", &query],
    )
}

pub(crate) fn run_hub_gh_json(
    root: &str,
    host: &str,
    login: Option<&str>,
    args: &[&str],
) -> Result<Value, String> {
    serde_json::from_slice(&run_hub_gh(root, host, login, args)?)
        .map_err(|error| format!("Failed to decode GitHub response: {error}"))
}

/// `api --paginate`: a list with one item per page.
fn run_hub_gh_pages(
    root: &str,
    host: &str,
    login: Option<&str>,
    args: &[&str],
) -> Result<Value, String> {
    github_cli::pages(&run_hub_gh(root, host, login, args)?).map(Value::Array)
}

fn run_hub_gh(
    root: &str,
    host: &str,
    login: Option<&str>,
    args: &[&str],
) -> Result<Vec<u8>, String> {
    let auth = resolve_auth_context(host, login)?;
    let gh = resolve_cli_binary("gh")?;
    let mut command = Command::new(gh);
    command.current_dir(root).args(args).env("GH_HOST", host);
    if let Some(auth) = auth.as_ref() {
        command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let output = command.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "GitHub CLI request failed.".to_string()
        } else {
            stderr
        });
    }
    Ok(output.stdout)
}

pub fn list_pull_requests_json(
    root: &str,
    host: &str,
    login: Option<&str>,
) -> Result<Value, String> {
    run_hub_gh_json(
        root,
        host,
        login,
        &[
            "pr",
            "list",
            "--state",
            "open",
            "--limit",
            "100",
            "--json",
            // No `body`: the list does not show it, the detail reads it.
            "number,title,url,state,isDraft,headRefName,baseRefName,author,reviewDecision,reviewRequests,latestReviews,additions,deletions,changedFiles,comments,statusCheckRollup,updatedAt",
        ],
    )
}

pub fn pull_request_detail_json(
    root: &str,
    host: &str,
    number: u32,
    login: Option<&str>,
) -> Result<Value, String> {
    run_hub_gh_json(
        root,
        host,
        login,
        &[
            "pr",
            "view",
            &number.to_string(),
            "--json",
            "title,body,comments,statusCheckRollup,state,isDraft,mergeable,mergeStateStatus,headRefOid,headRefName,isCrossRepository,autoMergeRequest,url,reviews,commits,files,baseRefName",
        ],
    )
}

/// Checks of a PR, with the bucket (`pass`/`fail`/`pending`/…) used to find
/// failures. `--json` exits 0 even when checks fail.
pub fn pull_request_checks_json(
    root: &str,
    host: &str,
    number: u32,
    login: Option<&str>,
) -> Result<Value, String> {
    let number = number.to_string();
    let fields = "name,bucket,link,workflow";
    let checks = run_hub_gh_json(
        root,
        host,
        login,
        &["pr", "checks", &number, "--json", fields],
    );
    match checks {
        Err(error) if github_cli::lacks_json(&error) => {
            let args = ["pr", "view", &number, "--json", "statusCheckRollup"];
            let view = run_hub_gh_json(root, host, login, &args)?;
            Ok(github_cli::checks_of_rollup(&view["statusCheckRollup"]))
        }
        checks => checks,
    }
}

/// Output of the failed steps of one Actions job.
pub fn failed_job_log(
    root: &str,
    host: &str,
    job_id: u64,
    login: Option<&str>,
) -> Result<String, String> {
    let auth = resolve_auth_context(host, login)?;
    let gh = resolve_cli_binary("gh")?;
    let output = crate::process::run_command_with_timeout(
        &gh,
        |command| {
            command
                .current_dir(root)
                .args(["run", "view", "--job", &job_id.to_string(), "--log-failed"])
                .env("GH_HOST", host);
            if let Some(auth) = auth.as_ref() {
                command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
            }
        },
        std::time::Duration::from_secs(20),
    )?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn repository_merge_capabilities_json(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    login: Option<&str>,
) -> Result<Value, String> {
    let endpoint = format!("/repos/{namespace}/{repo}");
    run_hub_gh_json(root, host, login, &["api", "--hostname", host, &endpoint])
}

pub fn pull_request_merge_state_json(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    number: u32,
    login: Option<&str>,
) -> Result<Value, String> {
    let repository = format!("{host}/{namespace}/{repo}");
    run_hub_gh_json(
        root,
        host,
        login,
        &[
            "pr",
            "view",
            &number.to_string(),
            "--repo",
            &repository,
            "--json",
            "state,url,autoMergeRequest",
        ],
    )
}

pub fn merge_pull_request(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    number: u32,
    method: dcc_core::domain::forge::PullRequestHubMergeMethod,
    expected_head_sha: &str,
    when_ready: bool,
    login: Option<&str>,
) -> Result<(), String> {
    let gh = resolve_cli_binary("gh")?;
    let auth = resolve_auth_context(host, login)?;
    let repository = format!("{host}/{namespace}/{repo}");
    let number = number.to_string();
    let method_flag = match method {
        dcc_core::domain::forge::PullRequestHubMergeMethod::Merge => "--merge",
        dcc_core::domain::forge::PullRequestHubMergeMethod::Squash => "--squash",
        dcc_core::domain::forge::PullRequestHubMergeMethod::Rebase => "--rebase",
    };
    let mut command = Command::new(gh);
    command
        .current_dir(root)
        .args([
            "pr",
            "merge",
            &number,
            "--repo",
            &repository,
            method_flag,
            "--match-head-commit",
            expected_head_sha,
        ])
        .args(super::github_merge::merge_flags(when_ready))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(auth) = auth.as_ref() {
        command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let output = command.output().map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let detail = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Err(if detail.trim().is_empty() {
        "GitHub did not accept the pull request merge.".to_string()
    } else {
        detail.trim().to_string()
    })
}

pub fn pull_request_files_json(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    number: u32,
    login: Option<&str>,
) -> Result<Value, String> {
    let endpoint = format!("/repos/{namespace}/{repo}/pulls/{number}/files?per_page=100");
    let pages = run_hub_gh_pages(
        root,
        host,
        login,
        &[
            "api",
            "--hostname",
            host,
            "--paginate",
            &endpoint,
        ],
    )?;
    let files = pages
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|page| page.as_array().into_iter().flatten().cloned())
        .collect();
    Ok(Value::Array(files))
}

pub fn submit_pull_request_review_json(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    number: u32,
    payload: &Value,
    login: Option<&str>,
) -> Result<Value, String> {
    let auth = resolve_auth_context(host, login)?;
    let endpoint = format!("/repos/{namespace}/{repo}/pulls/{number}/reviews");
    let gh = resolve_cli_binary("gh")?;
    let mut command = Command::new(gh);
    command
        .current_dir(root)
        .args([
            "api",
            "--hostname",
            host,
            "--method",
            "POST",
            &endpoint,
            "--input",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(auth) = auth.as_ref() {
        command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let payload = serde_json::to_vec(payload)
        .map_err(|error| format!("Failed to encode GitHub review: {error}"))?;
    child
        .stdin
        .take()
        .ok_or_else(|| "Failed to open GitHub review input.".to_string())?
        .write_all(&payload)
        .map_err(|error| error.to_string())?;
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        let detail = format!(
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return Err(detail.trim().to_string());
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("Failed to decode GitHub review response: {error}"))
}

pub fn create_pull_request_comment_json(
    root: &str,
    host: &str,
    namespace: &str,
    repo: &str,
    number: u32,
    body: &str,
    login: Option<&str>,
) -> Result<Value, String> {
    let endpoint = format!("/repos/{namespace}/{repo}/issues/{number}/comments");
    run_hub_gh_json(
        root,
        host,
        login,
        &[
            "api",
            "--hostname",
            host,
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
        parse_github_active_login_for_host, parse_github_authenticated_hosts,
        parse_github_logins_for_host, parse_repo_push_permission, resolve_change_request_url_json,
    };

    use crate::forge::accounts::RepoAccess;
    use std::env;

    fn required_smoke_env(name: &str) -> String {
        env::var(name)
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| panic!("{name} is required for this smoke test"))
    }

    #[test]
    fn parses_active_github_login_from_json() {
        let output = r#"{
            "hosts": {
                "github.com": [
                    {"state":"success","login":"demo-user","active":true},
                    {"state":"success","login":"backup-user","active":false}
                ]
            }
        }"#;
        assert_eq!(
            parse_github_active_login_for_host(output, "github.com").unwrap(),
            Some("demo-user".to_string())
        );
    }

    #[test]
    fn parses_github_logins_for_requested_host_only() {
        let output = r#"{
            "hosts": {
                "github.com": [
                    {"state":"success","login":"demo-user","active":true},
                    {"state":"failure","login":"stale-user","active":false}
                ],
                "ghe.example.com": [
                    {"state":"success","login":"enterprise-user","active":true}
                ]
            }
        }"#;
        assert_eq!(
            parse_github_logins_for_host(output, "github.com").unwrap(),
            vec!["demo-user".to_string()]
        );
    }

    #[test]
    fn parses_github_authenticated_hosts_only() {
        let output = r#"{
            "hosts": {
                "github.com": [
                    {"state":"success","login":"demo-user","active":true}
                ],
                "ghe.example.com": [
                    {"state":"success","login":"enterprise-user","active":true}
                ],
                "stale.example.com": [
                    {"state":"failure","login":"old-user","active":false}
                ]
            }
        }"#;
        assert_eq!(
            parse_github_authenticated_hosts(output).unwrap(),
            vec!["ghe.example.com".to_string(), "github.com".to_string()]
        );
    }

    #[test]
    fn parses_repo_push_permission_push_when_explicitly_allowed() {
        let payload = br#"{"permissions":{"push":true}}"#;
        assert_eq!(
            parse_repo_push_permission(payload).unwrap(),
            RepoAccess::Push
        );
    }

    #[test]
    fn parses_repo_push_permission_probable_when_permissions_missing() {
        let payload = br#"{"id":1,"name":"repo"}"#;
        assert_eq!(
            parse_repo_push_permission(payload).unwrap(),
            RepoAccess::Probable
        );
    }

    #[test]
    #[ignore = "requires an authenticated gh CLI and an open cross-repository PR fixture"]
    fn authenticated_smoke_github_fork_pull_request() {
        let url = required_smoke_env("DCC_SMOKE_GITHUB_PR_URL");
        let target_repository =
            required_smoke_env("DCC_SMOKE_GITHUB_TARGET_REPOSITORY").to_ascii_lowercase();
        let host = env::var("DCC_SMOKE_GITHUB_HOST")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "github.com".to_string());
        let login = env::var("DCC_SMOKE_GITHUB_LOGIN")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let root = env::current_dir().expect("resolve current directory");
        let pull_request = resolve_change_request_url_json(
            root.to_string_lossy().as_ref(),
            &host,
            &url,
            login.as_deref(),
        )
        .expect("load GitHub pull request through the DCC adapter");
        assert_eq!(
            pull_request
                .get("state")
                .and_then(serde_json::Value::as_str),
            Some("OPEN")
        );
        let head_repository = pull_request
            .get("headRepository")
            .and_then(|value| value.get("nameWithOwner"))
            .and_then(serde_json::Value::as_str)
            .map(ToString::to_string)
            .or_else(|| {
                let owner = pull_request
                    .get("headRepositoryOwner")
                    .and_then(|value| value.get("login"))
                    .and_then(serde_json::Value::as_str)?;
                let name = pull_request
                    .get("headRepository")
                    .and_then(|value| value.get("name"))
                    .and_then(serde_json::Value::as_str)?;
                Some(format!("{owner}/{name}"))
            })
            .expect("GitHub head repository identity");
        assert_ne!(
            head_repository.to_ascii_lowercase(),
            target_repository,
            "the configured PR is not a fork"
        );
        assert!(pull_request
            .get("headRefOid")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|sha| !sha.is_empty()));
    }
}

pub(crate) fn run_hub_gh_json_input(
    root: &str,
    host: &str,
    login: Option<&str>,
    args: &[&str],
    payload: &Value,
) -> Result<Value, String> {
    let auth = resolve_auth_context(host, login)?;
    let gh = resolve_cli_binary("gh")?;
    let mut command = Command::new(gh);
    command
        .current_dir(root)
        .args(args)
        .args(["--input", "-"])
        .env("GH_HOST", host)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(auth) = auth.as_ref() {
        command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
    }
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let body = serde_json::to_vec(payload)
        .map_err(|error| format!("Failed to encode GitHub request: {error}"))?;
    child
        .stdin
        .take()
        .ok_or_else(|| "Failed to open GitHub request input.".to_string())?
        .write_all(&body)
        .map_err(|error| error.to_string())?;
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        let detail = format!(
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let detail = detail.trim();
        return Err(if detail.is_empty() {
            "GitHub CLI request failed.".to_string()
        } else {
            detail.to_string()
        });
    }
    if output.stdout.iter().all(u8::is_ascii_whitespace) {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("Failed to decode GitHub response: {error}"))
}

/// People who can be asked to review a pull request: GitHub's suggestions plus
/// the users assignable in the repository, filtered by `query` when given.
pub fn pull_request_reviewer_candidates_json(
    root: &str,
    host: &str,
    owner: &str,
    repo: &str,
    number: u32,
    query: Option<&str>,
    login: Option<&str>,
) -> Result<Value, String> {
    let graphql = "query($owner: String!, $repo: String!, $number: Int!, $q: String) { \
        repository(owner: $owner, name: $repo) { \
          pullRequest(number: $number) { \
            author { login } \
            suggestedReviewers { reviewer { login name avatarUrl } } \
          } \
          assignableUsers(first: 50, query: $q) { nodes { login name avatarUrl } } \
        } \
      }";
    let mut args = vec![
        "api".to_string(),
        "graphql".to_string(),
        "--hostname".to_string(),
        host.to_string(),
        "--raw-field".to_string(),
        format!("query={graphql}"),
        "--raw-field".to_string(),
        format!("owner={owner}"),
        "--raw-field".to_string(),
        format!("repo={repo}"),
        "--field".to_string(),
        format!("number={number}"),
    ];
    if let Some(query) = query.map(str::trim).filter(|value| !value.is_empty()) {
        args.push("--raw-field".to_string());
        args.push(format!("q={query}"));
    }
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    run_hub_gh_json(root, host, login, &args)
}

/// Asks (`add`) or stops asking (`remove`) people to review a pull request.
/// Asking someone who already reviewed sends them a new request.
pub fn update_pull_request_requested_reviewers_json(
    root: &str,
    host: &str,
    owner: &str,
    repo: &str,
    number: u32,
    logins: &[String],
    remove: bool,
    login: Option<&str>,
) -> Result<Value, String> {
    let endpoint = format!("/repos/{owner}/{repo}/pulls/{number}/requested_reviewers");
    let method = if remove { "DELETE" } else { "POST" };
    run_hub_gh_json_input(
        root,
        host,
        login,
        &[
            "api",
            "--hostname",
            host,
            "--method",
            method,
            "-H",
            "Accept: application/vnd.github+json",
            &endpoint,
        ],
        &serde_json::json!({ "reviewers": logins }),
    )
}
