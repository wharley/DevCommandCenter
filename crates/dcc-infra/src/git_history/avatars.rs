//! A commit author's picture on GitHub: the `noreply` address says it
//! outright; otherwise one GraphQL call reads it for several commits at
//! once. GitLab and authors without an account get none (initials).

use std::collections::HashMap;

use dcc_core::domain::forge::ForgeCliProvider;
use serde_json::Value;

use super::is_object_name;
use crate::forge::remote::resolve_workspace_forge_target;
use crate::forge::{resolve_cli_binary, run_forge_cli_command};

/// GitHub's picture for its own `noreply` address (`123+login@…` or
/// `login@…`), with no call.
pub fn noreply_avatar(email: &str) -> Option<String> {
    let local = email
        .trim()
        .to_ascii_lowercase()
        .strip_suffix("@users.noreply.github.com")?
        .to_string();
    if let Some((id, _)) = local.split_once('+') {
        if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) {
            return Some(format!("https://avatars.githubusercontent.com/u/{id}?s=64"));
        }
    }
    let login_ok =
        !local.is_empty() && local.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    login_ok.then(|| format!("https://github.com/{local}.png?size=64"))
}

/// The authors' pictures of `shas` (at most 20), by commit, in one call to
/// the checkout's GitHub. Empty off GitHub.
pub fn commit_avatars(root: &str, shas: &[String]) -> Result<HashMap<String, String>, String> {
    let shas: Vec<&String> = shas
        .iter()
        .filter(|sha| is_object_name(sha))
        .take(20)
        .collect();
    if shas.is_empty() {
        return Ok(HashMap::new());
    }
    let Some(target) = resolve_workspace_forge_target(root)? else {
        return Ok(HashMap::new());
    };
    if target.provider != ForgeCliProvider::Github {
        return Ok(HashMap::new());
    }
    let host = target.remote.host.split(':').next().unwrap_or("github.com");
    let query = query(&shas);
    let gh = resolve_cli_binary("gh")?;
    let output = run_forge_cli_command(&gh, |command| {
        command.current_dir(root).args([
            "api",
            "graphql",
            "--hostname",
            host,
            "-F",
            &format!("owner={}", target.remote.namespace),
            "-F",
            &format!("name={}", target.remote.repo),
            "-f",
            &format!("query={query}"),
        ]);
    })?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    let value: Value = serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
    Ok(parse(&value, &shas))
}

fn query(shas: &[&String]) -> String {
    let commits: String = shas
        .iter()
        .enumerate()
        .map(|(index, sha)| {
            format!(
                "c{index}: object(oid: \"{sha}\") {{ ... on Commit {{ author {{ user {{ avatarUrl(size: 64) }} }} }} }} "
            )
        })
        .collect();
    format!(
        "query($owner: String!, $name: String!) {{ repository(owner: $owner, name: $name) {{ {commits}}} }}"
    )
}

fn parse(value: &Value, shas: &[&String]) -> HashMap<String, String> {
    let repository = &value["data"]["repository"];
    shas.iter()
        .enumerate()
        .filter_map(|(index, sha)| {
            let url = repository[format!("c{index}")]["author"]["user"]["avatarUrl"].as_str()?;
            Some(((*sha).clone(), url.to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_noreply_address_is_its_own_picture() {
        assert_eq!(
            noreply_avatar("12345+wharley@users.noreply.github.com").as_deref(),
            Some("https://avatars.githubusercontent.com/u/12345?s=64")
        );
        assert_eq!(
            noreply_avatar("wharley@users.noreply.github.com").as_deref(),
            Some("https://github.com/wharley.png?size=64")
        );
        assert_eq!(noreply_avatar("dev@zedy.com.br"), None);
        assert_eq!(noreply_avatar("a b@users.noreply.github.com"), None);
    }

    #[test]
    fn one_query_reads_every_commit() {
        let shas = ["a".repeat(40), "b".repeat(40)];
        let refs: Vec<&String> = shas.iter().collect();
        let text = query(&refs);
        assert!(text.contains(&format!("c0: object(oid: \"{}\")", shas[0])));
        assert!(text.contains(&format!("c1: object(oid: \"{}\")", shas[1])));
        let value: Value = serde_json::json!({"data": {"repository": {
            "c0": {"author": {"user": {"avatarUrl": "https://x/u/1"}}},
            "c1": {"author": {"user": null}},
        }}});
        let found = parse(&value, &refs);
        assert_eq!(
            found.get(&shas[0]).map(String::as_str),
            Some("https://x/u/1")
        );
        assert!(!found.contains_key(&shas[1]), "no account, no picture");
    }
}
