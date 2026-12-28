//! The checks behind an agent's watches (`dcc_core::domain::agent_watch`):
//! a pull request through the person's `gh`, a branch's head through git,
//! a public https page. Built in: no command the agent wrote ever runs.
//! Blocking; the clock runs them off the async threads.

use std::io::Read;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use dcc_core::domain::agent_watch::{
    checks_word, head_value, pr_value, url_value, Observation, WatchTarget,
};
use dcc_infra::forge::github_read::GithubRead;
use dcc_infra::forge::github_read_run::run_github_read;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::github_tool_repo::{project_checkout, project_target};

const URL_TIMEOUT: Duration = Duration::from_secs(15);
const URL_MAX_BYTES: u64 = 2 * 1024 * 1024;
const URL_MAX_REDIRECTS: usize = 3;

/// One check of `target` for an agent working in `projects`.
pub fn observe(db_path: &Path, projects: &[String], target: &WatchTarget) -> Observation {
    let seen = match target {
        WatchTarget::PrChecks { repository, number } => pr_checks(db_path, projects, repository, *number),
        WatchTarget::BranchHead {
            project_id,
            branch,
            remote,
        } => project_checkout(db_path, project_id, projects)
            .and_then(|(_, root)| branch_head(Path::new(&root), branch, remote.as_deref())),
        WatchTarget::Url { url } => page(url),
        WatchTarget::CheckBack { .. } => Err("a check-back has nothing to check".to_string()),
    };
    match seen {
        Ok(value) => Observation::Seen(value),
        Err(error) => Observation::Failed(error),
    }
}

/// The target as kept: a pull request under its repository's own
/// owner/name (a project's name resolves to it) and a branch under its
/// project's id, so a repeat is the same and a new name changes nothing.
pub fn canonical(db_path: &Path, projects: &[String], target: WatchTarget) -> Result<WatchTarget, String> {
    match target {
        WatchTarget::PrChecks { repository, number } => {
            let found = project_target(db_path, &repository, projects)?;
            Ok(WatchTarget::PrChecks {
                repository: found.repo.full(),
                number,
            })
        }
        WatchTarget::BranchHead {
            project_id,
            branch,
            remote,
        } => {
            let (project_id, _) = project_checkout(db_path, &project_id, projects)?;
            Ok(WatchTarget::BranchHead {
                project_id,
                branch,
                remote,
            })
        }
        other => Ok(other),
    }
}

fn pr_checks(
    db_path: &Path,
    projects: &[String],
    repository: &str,
    number: u64,
) -> Result<std::collections::BTreeMap<String, String>, String> {
    let target = project_target(db_path, repository, projects)?;
    let view = run_github_read(&target, &GithubRead::PullRequest(number))?;
    Ok(pr_value_of(&view))
}

/// The watch's value out of `gh pr view`'s answer, reduced.
pub fn pr_value_of(view: &Value) -> std::collections::BTreeMap<String, String> {
    let text = |key: &str| view.get(key).and_then(Value::as_str).unwrap_or_default();
    let checks: Vec<(String, String)> = view
        .get("checks")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|check| {
            let field = |key: &str| check.get(key).and_then(Value::as_str).unwrap_or_default();
            let result = field("result");
            let running = matches!(
                result.to_ascii_uppercase().as_str(),
                "" | "PENDING" | "QUEUED" | "IN_PROGRESS" | "EXPECTED" | "WAITING" | "REQUESTED"
            );
            let name = if field("name").is_empty() { field("workflow") } else { field("name") };
            (name.to_string(), if running { String::new() } else { result.to_string() })
        })
        .collect();
    let merge = if text("mergeState").is_empty() { text("mergeable") } else { text("mergeState") };
    pr_value(
        text("state"),
        view.get("isDraft").and_then(Value::as_bool).unwrap_or(false),
        &checks_word(&checks),
        if merge.is_empty() { "unknown" } else { merge },
    )
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|error| format!("git: {error}"))?;
    if !output.status.success() {
        return Err(format!("git exited {}", output.status.code().unwrap_or(-1)));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn is_sha(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.chars().all(|c| c.is_ascii_hexdigit())
}

fn branch_head(
    root: &Path,
    branch: &str,
    remote: Option<&str>,
) -> Result<std::collections::BTreeMap<String, String>, String> {
    let reference = format!("refs/heads/{branch}");
    let sha = match remote {
        None => git(root, &["rev-parse", "--verify", "--quiet", &format!("{reference}^{{commit}}")])
            .map_err(|_| format!("Branch {branch} was not found."))?,
        Some(remote) => {
            let remotes = git(root, &["remote"])?;
            if !remotes.lines().any(|line| line.trim() == remote) {
                return Err(format!("Remote {remote} is not configured."));
            }
            git(root, &["ls-remote", remote, &reference])?
                .lines()
                .map(|line| line.split_whitespace().collect::<Vec<_>>())
                .find(|fields| fields.get(1) == Some(&reference.as_str()))
                .and_then(|fields| fields.first().map(|sha| sha.to_string()))
                .ok_or_else(|| format!("Branch {branch} was not found on {remote}."))?
        }
    };
    if !is_sha(&sha) {
        return Err(format!("Branch {branch} was not found."));
    }
    Ok(head_value(&sha))
}

/// The address the watch reaches `host` at: one whose every address is
/// public, pinned so the request goes where the check looked.
fn public_host(host: &str, port: u16) -> Result<SocketAddr, String> {
    let addresses: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|error| format!("{host}: {error}"))?
        .collect();
    if let Some(address) = addresses.iter().find(|address| !is_public(&address.ip())) {
        return Err(format!("{host} is not a public address ({})", address.ip()));
    }
    addresses
        .first()
        .copied()
        .ok_or_else(|| format!("{host} has no address"))
}

pub fn is_public(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            !(ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast()
                || ip.is_documentation()
                || a == 0
                || (a == 100 && (64..128).contains(&b))
                || a >= 224)
        }
        IpAddr::V6(ip) => {
            let first = ip.segments()[0];
            match ip.to_ipv4_mapped() {
                Some(v4) => is_public(&IpAddr::V4(v4)),
                None => !(ip.is_loopback()
                    || ip.is_unspecified()
                    || ip.is_multicast()
                    || (first & 0xfe00) == 0xfc00
                    || (first & 0xffc0) == 0xfe80),
            }
        }
    }
}

/// A public https page: its status and a hash of its body. Redirects are
/// followed by hand, each one https and public again.
fn page(url: &str) -> Result<std::collections::BTreeMap<String, String>, String> {
    let mut current = reqwest::Url::parse(url).map_err(|error| error.to_string())?;
    for _ in 0..=URL_MAX_REDIRECTS {
        if current.scheme() != "https" || !current.username().is_empty() || current.password().is_some() {
            return Err("the page must be a plain https address".to_string());
        }
        let host = current.host_str().ok_or("the address has no host")?.to_string();
        let address = public_host(&host, current.port_or_known_default().unwrap_or(443))?;
        let client = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(URL_TIMEOUT)
            .no_proxy()
            .resolve(&host, address)
            .build()
            .map_err(|error| error.to_string())?;
        let response = client
            .get(current.clone())
            .header("Accept", "*/*")
            .send()
            .map_err(|error| error.to_string())?;
        let status = response.status();
        if status.is_redirection() {
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .ok_or("a redirect without a location")?;
            current = current.join(location).map_err(|error| error.to_string())?;
            continue;
        }
        let mut body = Vec::new();
        response
            .take(URL_MAX_BYTES)
            .read_to_end(&mut body)
            .map_err(|error| error.to_string())?;
        let hash = hex::encode(Sha256::digest(&body));
        return Ok(url_value(status.as_u16(), &hash));
    }
    Err("too many redirects".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_pull_request_reads_as_its_state_checks_and_merge() {
        let view = json!({
            "state": "OPEN", "isDraft": false, "mergeState": "BLOCKED",
            "checks": [
                {"name": "lint", "result": "SUCCESS"},
                {"name": "test", "result": "IN_PROGRESS"}
            ]
        });
        let value = pr_value_of(&view);
        assert_eq!(value["pr"], "open");
        assert_eq!(value["checks"], "pending");
        assert_eq!(value["merge"], "blocked");
        let failed = json!({"state": "OPEN", "checks": [{"workflow": "CI", "result": "FAILURE"}]});
        assert_eq!(pr_value_of(&failed)["checks"], "failing (CI)");
    }

    #[test]
    fn only_public_addresses_are_reached() {
        for private in ["127.0.0.1", "10.1.2.3", "192.168.0.10", "172.16.4.4", "169.254.169.254", "100.64.0.1", "::1", "fd00::1", "fe80::1", "::ffff:127.0.0.1"] {
            assert!(!is_public(&private.parse().unwrap()), "{private}");
        }
        for public in ["8.8.8.8", "140.82.112.3", "2606:4700::1111"] {
            assert!(is_public(&public.parse().unwrap()), "{public}");
        }
        assert!(page("http://example.com").is_err());
        assert!(page("https://127.0.0.1/").is_err());
    }
}
