//! The `gh` a computer has, whatever its age. Linux distributions ship old
//! ones (Ubuntu 26.04: 2.46) and offer no newer, so what DCC asks must work
//! there too: `auth status --json` came with 2.81, `pr checks --json` with
//! 2.50, `api --slurp` with 2.48, and the `baseRefOid` of a pull request
//! after 2.46 as well.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use serde_json::{json, Value};

use super::run_forge_cli_command;

/// What `gh auth status` answered: `hosts` as its `--json hosts` gives it,
/// and everything it said, for the errors.
pub(super) struct AuthAnswer {
    pub ok: bool,
    pub hosts: String,
    pub said: String,
}

/// The ones without `auth status --json`, so each is asked twice only once.
static TEXT_ONLY: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Default::default);

pub(super) fn lacks_json(said: &str) -> bool {
    said.contains("unknown flag: --json")
}

pub(super) fn auth_status(gh: &Path, host: Option<&str>) -> Result<AuthAnswer, String> {
    let ask = |json: bool| {
        run_forge_cli_command(gh, |command| {
            command.args(["auth", "status"]);
            if let Some(host) = host {
                command.args(["--hostname", host]);
            }
            if json {
                command.args(["--json", "hosts"]);
            }
        })
        .map(|output| {
            let hosts = String::from_utf8_lossy(&output.stdout).to_string();
            AuthAnswer {
                ok: output.status.success(),
                said: format!("{hosts}\n{}", String::from_utf8_lossy(&output.stderr)),
                hosts,
            }
        })
    };
    let text_only = || TEXT_ONLY.lock().unwrap_or_else(|lock| lock.into_inner());
    if !text_only().contains(gh) {
        let answer = ask(true)?;
        if answer.ok || !lacks_json(&answer.said) {
            return Ok(answer);
        }
        text_only().insert(gh.to_path_buf());
    }
    let mut answer = ask(false)?;
    let hosts = hosts_in_text(&answer.said);
    // It fails as a whole when one of several accounts does.
    answer.ok |= hosts
        .values()
        .flatten()
        .any(|account| account["state"] == "success");
    answer.hosts = json!({ "hosts": hosts }).to_string();
    Ok(answer)
}

/// The accounts out of the text people read (Orca's `parseAuthStatus`):
/// "Logged in to HOST account NAME (…)", "… as NAME (…)" before 2.40, then
/// "Active account: true"; "Failed to log in to HOST account NAME" is one
/// whose login no longer works, "Timeout trying to log in to" is the network.
fn hosts_in_text(text: &str) -> HashMap<String, Vec<Value>> {
    let mut hosts: HashMap<String, Vec<Value>> = HashMap::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        let said = ["Logged in to ", " log in to "]
            .iter()
            .find_map(|words| line.split_once(words));
        if let Some((before, rest)) = said {
            let state = if before.contains("Timeout") {
                "timeout"
            } else if before.contains("Failed to") {
                "error"
            } else {
                "success"
            };
            let mut words = rest.split_whitespace();
            current = None;
            if let (Some(host), Some("account" | "as"), Some(login)) =
                (words.next(), words.next(), words.next())
            {
                hosts
                    .entry(host.to_string())
                    .or_default()
                    .push(json!({ "state": state, "login": login, "active": false }));
                current = Some(host.to_string());
            }
        } else if line.contains("Active account: true") {
            if let Some(account) = current
                .as_ref()
                .and_then(|host| hosts.get_mut(host))
                .and_then(|accounts| accounts.last_mut())
            {
                account["active"] = json!(true);
            }
        }
    }
    hosts
}

/// What `api --paginate` printed, one item per page, as `--slurp` would: one
/// document after the other, or the pages of a list already joined.
pub(super) fn pages(stdout: &[u8]) -> Result<Vec<Value>, String> {
    serde_json::Deserializer::from_slice(stdout)
        .into_iter::<Value>()
        .collect::<Result<_, _>>()
        .map_err(|error| format!("Failed to decode GitHub response: {error}"))
}

/// `pr checks --json name,bucket,link,workflow`, out of the pull request's
/// `statusCheckRollup`: of a check that ran again, the last run.
pub(super) fn checks_of_rollup(rollup: &Value) -> Value {
    let mut checks: Vec<(Value, &str)> = Vec::new();
    for entry in rollup.as_array().into_iter().flatten() {
        let text = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default();
        // A commit status (`context`) or a check run.
        let (name, state, link) = if text("context").is_empty() {
            let state = if text("status") == "COMPLETED" {
                text("conclusion")
            } else {
                text("status")
            };
            (text("name"), state, text("detailsUrl"))
        } else {
            (text("context"), text("state"), text("targetUrl"))
        };
        let check = json!({
            "name": name,
            "bucket": bucket(state),
            "link": link,
            "workflow": text("workflowName"),
        });
        let started = text("startedAt");
        let same = checks.iter_mut().find(|(seen, _)| {
            seen["name"] == check["name"] && seen["workflow"] == check["workflow"]
        });
        match same {
            Some(seen) if seen.1 <= started => *seen = (check, started),
            Some(_) => {}
            None => checks.push((check, started)),
        }
    }
    checks.into_iter().map(|(check, _)| check).collect()
}

/// gh's own buckets (`pkg/cmd/pr/checks/aggregate.go`).
fn bucket(state: &str) -> &'static str {
    match state {
        "SUCCESS" => "pass",
        "SKIPPED" | "NEUTRAL" => "skipping",
        "ERROR" | "FAILURE" | "TIMED_OUT" | "ACTION_REQUIRED" => "fail",
        "CANCELLED" => "cancel",
        _ => "pending",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// gh 2.46 on Ubuntu 26.04, with a second account whose token expired.
    const OLD_TEXT: &str = "github.com
  ✓ Logged in to github.com account octo (/home/o/.config/gh/hosts.yml)
  - Active account: false
  - Token scopes: 'gist', 'read:org', 'repo'
  ✓ Logged in to github.com account octo-work (GH_TOKEN)
  - Active account: true
  X Failed to log in to github.com account gone (/home/o/.config/gh/hosts.yml)
  - Active account: true
ghe.example.com
  ✓ Logged in to ghe.example.com as octo (oauth_token)
";

    #[test]
    fn the_accounts_come_out_of_the_text_of_an_old_gh() {
        let hosts = hosts_in_text(OLD_TEXT);
        assert_eq!(
            hosts["github.com"],
            [
                json!({ "state": "success", "login": "octo", "active": false }),
                json!({ "state": "success", "login": "octo-work", "active": true }),
                json!({ "state": "error", "login": "gone", "active": true }),
            ]
        );
        assert_eq!(hosts["ghe.example.com"][0]["login"], "octo");
        assert!(hosts_in_text("You are not logged into any GitHub hosts.").is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_gh_without_json_is_read_as_text_and_not_asked_for_json_again() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let gh = dir.path().join("gh");
        let asked = dir.path().join("asked");
        std::fs::write(
            &gh,
            format!(
                "#!/bin/sh\necho \"$*\" >> '{}'\ncase \"$*\" in *--json*) echo 'unknown flag: --json' >&2; exit 1;; esac\n\
                 echo '  ✓ Logged in to github.com account octo (x)'\necho '  - Active account: true'\n",
                asked.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
        for _ in 0..2 {
            let answer = auth_status(&gh, Some("github.com")).unwrap();
            assert!(answer.ok);
            let hosts: Value = serde_json::from_str(&answer.hosts).unwrap();
            assert_eq!(hosts["hosts"]["github.com"][0]["login"], "octo");
        }
        assert_eq!(
            std::fs::read_to_string(asked).unwrap(),
            "auth status --hostname github.com --json hosts\n\
             auth status --hostname github.com\nauth status --hostname github.com\n"
        );
    }

    #[test]
    fn pages_are_read_joined_or_one_after_the_other() {
        assert_eq!(pages(b"[1,2][3]").unwrap(), [json!([1, 2]), json!([3])]);
        assert_eq!(pages(b"[1,2,3]\n").unwrap(), [json!([1, 2, 3])]);
        assert_eq!(pages(b"{\"a\":1}\n{\"a\":2}").unwrap().len(), 2);
        assert!(pages(b"").unwrap().is_empty());
        assert!(pages(b"[1,").is_err());
    }

    #[test]
    fn the_checks_come_out_of_the_pull_request_with_the_last_run_of_each() {
        let run = |name: &str, conclusion: &str, at: &str| {
            json!({ "name": name, "workflowName": "CI", "status": "COMPLETED",
                "conclusion": conclusion, "startedAt": at, "detailsUrl": "https://x/job/1" })
        };
        let checks = checks_of_rollup(&json!([
            run("test", "SUCCESS", "2026-12-18T11:00:00Z"),
            run("test", "FAILURE", "2026-12-18T10:00:00Z"),
            run("lint", "FAILURE", "2026-12-18T10:00:00Z"),
            { "name": "e2e", "workflowName": "CI", "status": "IN_PROGRESS", "conclusion": "" },
            { "context": "Vercel", "state": "ERROR", "targetUrl": "https://v" },
        ]));
        let buckets: Vec<_> = checks
            .as_array()
            .unwrap()
            .iter()
            .map(|check| {
                (
                    check["name"].as_str().unwrap(),
                    check["bucket"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            buckets,
            [
                ("test", "pass"),
                ("lint", "fail"),
                ("e2e", "pending"),
                ("Vercel", "fail")
            ]
        );
        assert_eq!(checks[3]["link"], "https://v");
        assert_eq!(checks_of_rollup(&Value::Null), json!([]));
    }

    /// What `pr view` and `issue view` take in `--json` on gh 2.46. One field
    /// it does not know refuses the whole request.
    const OLD_FIELDS: &str =
        "additions assignees author autoMergeRequest baseRefName body changedFiles closed \
        closedAt comments commits createdAt deletions files headRefName headRefOid \
        headRepository headRepositoryOwner id isCrossRepository isDraft labels latestReviews \
        maintainerCanModify mergeCommit mergeStateStatus mergeable mergedAt mergedBy \
        milestone number potentialMergeCommit projectCards projectItems reactionGroups \
        reviewDecision reviewRequests reviews state statusCheckRollup title updatedAt url";

    #[test]
    fn an_old_gh_knows_every_field_asked_of_a_pull_request_or_issue() {
        let known: HashSet<&str> = OLD_FIELDS.split_whitespace().collect();
        let mut lists = 0;
        for source in [
            include_str!("github.rs"),
            include_str!("github_read.rs"),
            include_str!("github_issues.rs"),
        ] {
            for text in source.split('"') {
                let list = text.starts_with("number,") || text.contains(",url,");
                if !list || !text.chars().all(|c| c.is_ascii_alphabetic() || c == ',') {
                    continue;
                }
                lists += 1;
                for field in text.split(',') {
                    assert!(known.contains(field), "gh 2.46 has no `{field}`: {text}");
                }
            }
        }
        assert!(lists >= 9, "only {lists} field lists found");
    }
}
