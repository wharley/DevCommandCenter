//! A test's result as a comment of the person's on a GitHub pull request,
//! with its pictures and video sent by the GitHub CLI's own `--attach`
//! (2.99 and later): github.com takes files no other official way.

use std::path::Path;
use std::time::Duration;

use dcc_core::domain::test_proof::{without_missing_files, PROOF_MARK};
use serde_json::{json, Value};

use super::github::{resolve_auth_context, run_hub_gh_json, run_hub_gh_json_input};
use super::resolve_cli_binary;
use crate::process::run_command_with_timeout;

/// Up to 100 MB on a slow line; a hung one still ends.
const SEND_WAIT: Duration = Duration::from_secs(240);
const BODY: &str = "comentario.md";

/// A pull request, by where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub root: String,
    pub host: String,
    pub namespace: String,
    pub repo: String,
    pub login: Option<String>,
    pub number: u32,
}

impl Place {
    fn url(&self) -> String {
        format!(
            "https://{}/{}/{}/pull/{}",
            self.host, self.namespace, self.repo, self.number
        )
    }
}

/// Whether only those with access to the repository see what is sent there.
pub fn is_private(place: &Place) -> Result<bool, String> {
    let endpoint = format!("/repos/{}/{}", place.namespace, place.repo);
    let args = ["api", "--hostname", &place.host, &endpoint];
    let answer = run_hub_gh_json(&place.root, &place.host, place.login.as_deref(), &args)?;
    // "internal" is the company's, and so is not public either.
    Ok(answer["private"].as_bool().unwrap_or(false))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Posted {
    pub url: String,
    /// It is there, but not all of its files are: what the CLI said.
    pub missing: Option<String>,
}

fn comment_url(said: &str) -> Option<String> {
    said.split_whitespace()
        .find(|word| word.starts_with("https://") && word.contains("#issuecomment-"))
        .map(str::to_string)
}

/// Comments with `text`; `files` are names in `folder`, a folder of this
/// comment's own, where `text` refers to them.
pub fn comment(place: &Place, folder: &Path, text: &str, files: &[String]) -> Result<Posted, String> {
    std::fs::write(folder.join(BODY), text).map_err(|error| error.to_string())?;
    let auth = resolve_auth_context(&place.host, place.login.as_deref())?;
    let gh = resolve_cli_binary("gh")?;
    let output = run_command_with_timeout(
        gh,
        |command| {
            command
                .current_dir(folder)
                .env("GH_HOST", &place.host)
                .env("GH_PROMPT_DISABLED", "1")
                .args(["pr", "comment", &place.url(), "--body-file", BODY]);
            if let Some(auth) = auth.as_ref() {
                command.envs(auth.envs.iter().map(|(key, value)| (key, value)));
            }
            for file in files {
                command.args(["--attach", &format!("./{file}")]);
            }
        },
        SEND_WAIT,
    )?;
    let url = comment_url(&String::from_utf8_lossy(&output.stdout));
    let said = String::from_utf8_lossy(&output.stderr).trim().to_string();
    match url {
        Some(url) if output.status.success() => Ok(Posted { url, missing: None }),
        Some(url) => {
            let _ = tidy(place, &url);
            Ok(Posted {
                url,
                missing: Some(said),
            })
        }
        None if said.is_empty() => Err("GitHub CLI request failed.".to_string()),
        None => Err(said),
    }
}

/// Takes out of a comment what refers to files that did not get there.
fn tidy(place: &Place, url: &str) -> Result<(), String> {
    let id = url.rsplit("#issuecomment-").next().unwrap_or_default();
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Ok(());
    }
    let endpoint = format!(
        "/repos/{}/{}/issues/comments/{id}",
        place.namespace, place.repo
    );
    let login = place.login.as_deref();
    let args = ["api", "--hostname", &place.host, &endpoint];
    let comment = run_hub_gh_json(&place.root, &place.host, login, &args)?;
    let Some(text) = comment["body"].as_str().and_then(without_missing_files) else {
        return Ok(());
    };
    let args = ["api", "--hostname", &place.host, "--method", "PATCH", &endpoint];
    run_hub_gh_json_input(&place.root, &place.host, login, &args, &json!({ "body": text }))
        .map(|_| ())
}

const COMMENTS: &str = "query($owner:String!,$repo:String!,$number:Int!){repository(owner:$owner,name:$repo){pullRequest(number:$number){comments(last:100){nodes{id url body isMinimized viewerDidAuthor}}}}}";
const OUTDATE: &str = "mutation($id:ID!){minimizeComment(input:{subjectId:$id,classifier:OUTDATED}){minimizedComment{isMinimized}}}";

/// The person's earlier results there, still open: only what DCC wrote.
fn earlier(answer: &Value, keep: &str) -> Vec<String> {
    answer
        .pointer("/data/repository/pullRequest/comments/nodes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|one| {
            one["viewerDidAuthor"] == true
                && one["isMinimized"] == false
                && one["url"].as_str() != Some(keep)
                && one["body"]
                    .as_str()
                    .is_some_and(|body| body.trim_start().starts_with(PROOF_MARK))
        })
        .filter_map(|one| one["id"].as_str().map(str::to_string))
        .collect()
}

/// Folds the results before the comment `keep` as outdated.
pub fn outdate_earlier(place: &Place, keep: &str) -> Result<(), String> {
    let ask = |query: &str, variables: Value| {
        run_hub_gh_json_input(
            &place.root,
            &place.host,
            place.login.as_deref(),
            &["api", "graphql", "--hostname", &place.host],
            &json!({ "query": query, "variables": variables }),
        )
    };
    let comments = ask(
        COMMENTS,
        json!({ "owner": place.namespace, "repo": place.repo, "number": place.number }),
    )?;
    for id in earlier(&comments, keep) {
        ask(OUTDATE, json!({ "id": id }))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_persons_own_earlier_results_are_folded() {
        let one = |id: &str, body: &str, mine: bool, minimized: bool| {
            json!({ "id": id, "url": format!("https://x/{id}"), "body": body,
                "viewerDidAuthor": mine, "isMinimized": minimized })
        };
        let result = format!("{PROOF_MARK}\n\n### ok");
        let quoted = format!("> {PROOF_MARK}");
        let answer = json!({ "data": { "repository": { "pullRequest": { "comments": { "nodes": [
            one("before", &result, true, false),
            one("folded", &result, true, true),
            one("theirs", &result, false, false),
            one("words", "ficou bom", true, false),
            one("quoted", &quoted, true, false),
            one("now", &result, true, false),
        ] } } } } });
        assert_eq!(earlier(&answer, "https://x/now"), ["before"]);
        assert!(earlier(&json!({}), "").is_empty());
    }

    #[test]
    fn the_comment_is_found_in_what_the_cli_says() {
        let said = "https://github.com/a/b/pull/7#issuecomment-123\n";
        assert_eq!(comment_url(said).unwrap(), said.trim());
        assert_eq!(comment_url("https://github.com/a/b/pull/7"), None);
    }
}
