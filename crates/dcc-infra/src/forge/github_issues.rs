//! A repository's open issues and one issue's detail, read through `gh` in
//! the repository's checkout (the hub's "Issues", A2). One call per
//! repository when the tab opens; the detail when an issue is picked.

use dcc_core::domain::issue_task::{IssueComment, IssueDetail, COMMENTS_KEPT};
use serde_json::Value;

use super::github::run_hub_gh_json;

/// `gh issue list`: the open ones, newest activity first.
pub fn list_issues_json(root: &str, host: &str, login: Option<&str>) -> Result<Value, String> {
    run_hub_gh_json(
        root,
        host,
        login,
        &[
            "issue",
            "list",
            "--state",
            "open",
            "--limit",
            "100",
            "--json",
            // No `body` nor `comments`: the list does not show them.
            "number,title,url,author,labels,assignees,updatedAt",
        ],
    )
}

/// `gh issue view`: what the detail and the task's first message need.
pub fn issue_view_json(
    root: &str,
    host: &str,
    login: Option<&str>,
    number: u32,
) -> Result<Value, String> {
    run_hub_gh_json(
        root,
        host,
        login,
        &[
            "issue",
            "view",
            &number.to_string(),
            "--json",
            "number,title,url,state,author,labels,body,comments,createdAt",
        ],
    )
}

fn text(value: &Value, pointer: &str) -> Option<String> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// The labels' names, in GitHub's order.
pub fn label_names(raw: &Value) -> Vec<String> {
    raw.get("labels")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|label| text(label, "/name"))
        .collect()
}

/// The logins of who the issue is assigned to.
pub fn assignee_logins(raw: &Value) -> Vec<String> {
    raw.get("assignees")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|actor| text(actor, "/login"))
        .collect()
}

/// `gh issue view`'s answer as the detail: state lowercased, the last
/// [`COMMENTS_KEPT`] comments with how many there were.
pub fn issue_detail(raw: &Value, repository: &str) -> Option<IssueDetail> {
    let comments: Vec<IssueComment> = raw
        .get("comments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|comment| IssueComment {
            author: text(comment, "/author/login").unwrap_or_default(),
            created_at: text(comment, "/createdAt").unwrap_or_default(),
            body: text(comment, "/body").unwrap_or_default(),
        })
        .collect();
    let total = comments.len();
    let kept = comments[total.saturating_sub(COMMENTS_KEPT)..].to_vec();
    Some(IssueDetail {
        url: text(raw, "/url")?,
        number: raw.get("number")?.as_u64()? as u32,
        repository: repository.to_string(),
        title: text(raw, "/title").unwrap_or_default(),
        state: text(raw, "/state").unwrap_or_default().to_lowercase(),
        author: text(raw, "/author/login"),
        labels: label_names(raw),
        body: text(raw, "/body").unwrap_or_default(),
        comments: kept,
        comments_total: total as u32,
        created_at: text(raw, "/createdAt").unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_detail_keeps_the_last_comments_and_counts_them_all() {
        let comments: Vec<Value> = (1..=15)
            .map(|n| {
                serde_json::json!({"author": {"login": format!("p{n}")}, "body": format!("c{n}"), "createdAt": "2026-12-07T10:00:00Z"})
            })
            .collect();
        let raw = serde_json::json!({
            "number": 142, "title": "Frete", "url": "https://github.com/acme/loja/issues/142",
            "state": "OPEN", "author": {"login": "ana"}, "labels": [{"name": "bug"}],
            "body": "corpo", "comments": comments, "createdAt": "2026-12-07T09:00:00Z"
        });
        let detail = issue_detail(&raw, "acme/loja").unwrap();
        assert_eq!(detail.state, "open");
        assert_eq!(detail.labels, ["bug"]);
        assert_eq!(detail.comments.len(), COMMENTS_KEPT);
        assert_eq!(detail.comments[0].author, "p4");
        assert_eq!(detail.comments_total, 15);
        assert!(issue_detail(&serde_json::json!({"number": 1}), "a/b").is_none());
    }

    #[test]
    fn labels_and_assignees_read_their_names() {
        let raw = serde_json::json!({
            "labels": [{"name": "bug", "color": "d73a4a"}, {"color": "x"}],
            "assignees": [{"login": "wharley"}]
        });
        assert_eq!(label_names(&raw), ["bug"]);
        assert_eq!(assignee_logins(&raw), ["wharley"]);
    }
}
