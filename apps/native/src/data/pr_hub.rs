//! The "Pull Requests" hub (`pull-requests-hub.tsx`): the open pull requests
//! across the projects (with the filters and the search), one's detail, a
//! comment, and how its times read. Through the desktop's
//! `/api/v1/pull-request-hub/*`. Blocking: call it off the UI thread.

use serde::Deserialize;
use serde_json::{Value, json};

use super::desktop_api::{ApiError, DesktopApi};

pub use dcc_core::domain::pr_review::hub::{
    Actor, Check, Comment, Commit, Detail, Item, MergeCapabilities, Review,
};

/// `PullRequestHubSinceReview`
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SinceViewerReview {
    pub reviewed_at: String,
    pub commits: u32,
    /// The author's comments on it.
    pub replies: u32,
    pub last_activity: Option<String>,
}

/// `PullRequestHubReviewed`: an open pull request the person reviewed, from
/// one search across every repository.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Reviewed {
    pub url: String,
    pub number: u32,
    /// `owner/name`
    pub repository: String,
    pub title: String,
    pub author: Option<String>,
    /// The person's latest review: `APPROVED`, `CHANGES_REQUESTED`,
    /// `COMMENTED` or `DISMISSED`.
    pub state: String,
    pub since: SinceViewerReview,
}

/// `PullRequestHubFailing`: one of the person's own open pull requests whose
/// checks fail, read in the same search, with its task when DCC has one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Failing {
    pub url: String,
    pub number: u32,
    /// `owner/name`
    pub repository: String,
    pub title: String,
    pub head_branch: String,
    pub head_sha: String,
    pub workspace_id: Option<String>,
    pub project_id: Option<String>,
    pub workspace_path: Option<String>,
}

/// `PullRequestHubReceived`: one of the person's own open pull requests
/// someone else reviewed or commented on, read in the same search.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Received {
    pub url: String,
    pub number: u32,
    /// `owner/name`
    pub repository: String,
    pub title: String,
    pub head_branch: String,
    pub last_activity: String,
    /// Who it came from, latest first.
    pub from: Vec<String>,
    pub workspace_id: Option<String>,
    pub project_id: Option<String>,
    pub workspace_path: Option<String>,
}

/// `PullRequestHubAsked`: a pull request that asks for the person's review
/// or an issue assigned to them, read in the same search.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Asked {
    pub url: String,
    pub number: u32,
    /// `owner/name`
    pub repository: String,
    pub title: String,
    pub author: Option<String>,
    pub updated_at: String,
    pub project_id: Option<String>,
}

/// `PullRequestHubReviewedOutput`
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReviewedList {
    pub items: Vec<Reviewed>,
    pub warnings: Vec<String>,
    pub failing: Vec<Failing>,
    pub received: Vec<Received>,
    pub requested: Vec<Asked>,
    pub issues: Vec<Asked>,
    /// Whose search it is, one per host.
    pub viewers: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Warning {
    pub repository_name: String,
    pub message: String,
}

/// `PullRequestHubListOutput`
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct List {
    pub items: Vec<Item>,
    pub warnings: Vec<Warning>,
}

/// `MERGE_METHODS`, in the menu's order.
pub const MERGE_METHODS: [&str; 3] = ["merge", "squash", "rebase"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    /// Waiting on the person's review, or reviewed by them: what needs them
    /// comes first, so it is the tab the hub opens on.
    #[default]
    Reviewing,
    /// Opened by the person.
    Mine,
    All,
}

impl Filter {
    pub const ALL: [Filter; 3] = [Filter::Reviewing, Filter::Mine, Filter::All];

    pub fn key(self) -> &'static str {
        match self {
            Filter::All => "all",
            Filter::Reviewing => "reviewing",
            Filter::Mine => "mine",
        }
    }
}

/// `filteredItems`: the filter, then the search over title, number (with
/// or without the `#`), repository, author and branch. `reviewed`: the person reviewed it ("Revisando").
pub fn filtered<'a>(
    items: &'a [Item],
    filter: Filter,
    search: &str,
    reviewed: impl Fn(&Item) -> bool,
) -> Vec<&'a Item> {
    let needle = search.trim().to_lowercase();
    items
        .iter()
        .filter(|item| match filter {
            Filter::All => true,
            Filter::Reviewing => item.review_requested_for_viewer || reviewed(item),
            Filter::Mine => item.created_by_viewer,
        })
        .filter(|item| {
            needle.is_empty()
                || format!(
                    "{} #{} {} {} {}",
                    item.title,
                    item.number,
                    item.repository_name,
                    item.author
                        .as_ref()
                        .map(|actor| actor.login.as_str())
                        .unwrap_or_default(),
                    item.head_branch
                )
                .to_lowercase()
                .contains(&needle)
        })
        .collect()
}

/// `relativeDate`: minutes (at least one), hours, then days, as
/// `Intl.RelativeTimeFormat(…, { numeric: "auto" })` says them.
pub fn relative_date(value: Option<&str>, now_ms: i64, english: bool) -> String {
    let Some(at) = value.and_then(super::time::parse_ms) else {
        return String::new();
    };
    let minutes = ((now_ms - at) / 60_000).max(1);
    let (count, unit) = if minutes < 60 {
        (minutes, "minute")
    } else if minutes / 60 < 24 {
        (minutes / 60, "hour")
    } else {
        (minutes / 60 / 24, "day")
    };
    let plural = count != 1;
    match (english, unit) {
        (true, "day") if count == 1 => "yesterday".into(),
        (false, "day") if count == 1 => "ontem".into(),
        (true, unit) => format!("{count} {unit}{} ago", if plural { "s" } else { "" }),
        (false, "minute") => format!("há {count} minuto{}", if plural { "s" } else { "" }),
        (false, "hour") => format!("há {count} hora{}", if plural { "s" } else { "" }),
        (false, _) => format!("há {count} dia{}", if plural { "s" } else { "" }),
    }
}

/// `mergeUnavailableReason`: why "Mesclar" is off, as an i18n key; `None`
/// when it can be used. `detail` is `None` while it is read.
pub fn merge_blocked(item: &Item, detail: Option<&Result<Detail, String>>) -> Option<&'static str> {
    let detail = match detail {
        None => return Some("pullRequests.merge.loadingCapabilities"),
        Some(Err(_)) => return Some("pullRequests.merge.capabilitiesUnavailable"),
        Some(Ok(detail)) => detail,
    };
    let Some(merge) = &detail.merge_capabilities else {
        return Some("pullRequests.merge.unsupportedProvider");
    };
    if !merge.viewer_can_merge {
        return Some("pullRequests.merge.noPermission");
    }
    if item.is_draft {
        return Some("pullRequests.merge.draftBlocked");
    }
    if merge.mergeable.as_deref() == Some("CONFLICTING") {
        return Some("pullRequests.merge.conflictsBlocked");
    }
    if merge.head_sha.as_deref().is_none_or(str::is_empty) {
        return Some("pullRequests.merge.commitUnavailable");
    }
    if merge.allowed_methods.is_empty() {
        return Some("pullRequests.merge.noMethods");
    }
    None
}

/// The list asks every project's forge and the detail reads the patches:
/// both wait on the network past the usual 20s.
const FORGE_WAIT: std::time::Duration = std::time::Duration::from_secs(90);

fn decode<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, ApiError> {
    serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
}

impl DesktopApi {
    /// `pullRequestHubList`
    pub fn pr_hub_list(&self) -> Result<List, ApiError> {
        decode(self.request_waiting(
            "POST",
            "/api/v1/pull-request-hub/list",
            Some(&json!({})),
            FORGE_WAIT,
        )?)
    }

    /// The open pull requests the person reviewed and what came since: one
    /// search (one `gh`) for every repository.
    /// `fresh`: search now (the Pull Requests screen); otherwise the
    /// server's latest search while it is recent.
    pub fn pr_hub_reviewed(&self, fresh: bool) -> Result<ReviewedList, ApiError> {
        decode(self.request_waiting(
            "POST",
            "/api/v1/pull-request-hub/reviewed",
            Some(&json!({ "fresh": fresh })),
            FORGE_WAIT,
        )?)
    }

    /// `pullRequestHubDetail`; `include_code` reads the patches too.
    pub fn pr_hub_detail(&self, item: &Item, include_code: bool) -> Result<Detail, ApiError> {
        let (api, root) = self.of_item(item);
        decode(api.request_waiting(
            "POST",
            "/api/v1/pull-request-hub/detail",
            Some(&json!({
                "repositoryRoot": root,
                "number": item.number,
                "forgeLogin": item.forge_login,
                "includeCode": include_code,
            })),
            FORGE_WAIT,
        )?)
    }

    /// `pullRequestHubMerge` on the reviewed commit: the forge's status and
    /// whether the branch went with it. `when_ready` leaves the merge to
    /// GitHub once the pull request's requirements are met.
    pub fn pr_hub_merge(
        &self,
        item: &Item,
        method: &str,
        head_sha: &str,
        delete_branch: bool,
        when_ready: bool,
    ) -> Result<(String, bool), ApiError> {
        let (api, root) = self.of_item(item);
        let value = api.post(
            "/api/v1/pull-request-hub/merge",
            &json!({
                "repositoryRoot": root,
                "number": item.number,
                "method": method,
                "expectedHeadSha": head_sha,
                "forgeLogin": item.forge_login,
                "deleteBranch": delete_branch,
                "whenReady": when_ready,
            }),
        )?;
        let status = value
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("submitted")
            .to_string();
        let deleted = value.get("branchDeleted").and_then(Value::as_bool) == Some(true);
        Ok((status, deleted))
    }

    /// `pullRequestHubComment`
    pub fn pr_hub_comment(&self, item: &Item, body: &str) -> Result<(), ApiError> {
        let (api, root) = self.of_item(item);
        api.post(
            "/api/v1/pull-request-hub/comment",
            &json!({
                "repositoryRoot": root,
                "number": item.number,
                "body": body,
                "forgeLogin": item.forge_login,
            }),
        )
        .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, title: &str, reviewing: bool, mine: bool) -> Item {
        Item {
            id: id.into(),
            title: title.into(),
            repository_name: "acme/app".into(),
            head_branch: "feat/login".into(),
            review_requested_for_viewer: reviewing,
            created_by_viewer: mine,
            author: Some(Actor {
                login: "ana".into(),
                ..Actor::default()
            }),
            ..Item::default()
        }
    }

    #[test]
    fn the_filters_and_the_search_narrow_the_list() {
        let items = [
            item("1", "Fix login", true, false),
            item("2", "Docs", false, true),
        ];
        assert_eq!(filtered(&items, Filter::All, "", |_| false).len(), 2);
        assert_eq!(
            filtered(&items, Filter::Reviewing, "", |_| false)[0].id,
            "1"
        );
        assert_eq!(filtered(&items, Filter::Mine, "", |_| false)[0].id, "2");
        assert_eq!(filtered(&items, Filter::All, "ANA", |_| false).len(), 2);
        assert_eq!(
            filtered(&items, Filter::All, "login", |_| false).len(),
            2,
            "the branch counts"
        );
        assert_eq!(filtered(&items, Filter::All, "docs", |_| false)[0].id, "2");
    }

    #[test]
    fn the_search_finds_a_pull_request_by_its_number() {
        let numbered = |id: &str, number| Item {
            number,
            ..item(id, "Fix login", false, false)
        };
        let items = [numbered("1", 1323), numbered("2", 87)];
        for search in ["1323", "#1323", " 132 "] {
            let found = filtered(&items, Filter::All, search, |_| false);
            assert_eq!(found.len(), 1, "{search}");
            assert_eq!(found[0].id, "1", "{search}");
        }
        assert!(filtered(&items, Filter::All, "#23", |_| false).is_empty());
    }

    #[test]
    fn merge_reads_its_reason_like_the_desktop() {
        let item = item("1", "Fix", false, false);
        assert_eq!(
            merge_blocked(&item, None),
            Some("pullRequests.merge.loadingCapabilities")
        );
        let detail = |merge: Option<MergeCapabilities>| {
            Ok(Detail {
                merge_capabilities: merge,
                ..Detail::default()
            })
        };
        assert_eq!(
            merge_blocked(&item, Some(&detail(None))),
            Some("pullRequests.merge.unsupportedProvider")
        );
        let ready = MergeCapabilities {
            allowed_methods: vec!["squash".into()],
            viewer_can_merge: true,
            mergeable: Some("MERGEABLE".into()),
            head_sha: Some("abc".into()),
            ..MergeCapabilities::default()
        };
        assert_eq!(
            merge_blocked(&item, Some(&detail(Some(ready.clone())))),
            None
        );
        let draft = Item {
            is_draft: true,
            ..item.clone()
        };
        assert_eq!(
            merge_blocked(&draft, Some(&detail(Some(ready.clone())))),
            Some("pullRequests.merge.draftBlocked")
        );
        let conflicting = MergeCapabilities {
            mergeable: Some("CONFLICTING".into()),
            ..ready.clone()
        };
        assert_eq!(
            merge_blocked(&item, Some(&detail(Some(conflicting)))),
            Some("pullRequests.merge.conflictsBlocked")
        );
        let no_sha = MergeCapabilities {
            head_sha: None,
            ..ready
        };
        assert_eq!(
            merge_blocked(&item, Some(&detail(Some(no_sha)))),
            Some("pullRequests.merge.commitUnavailable")
        );
    }

    #[test]
    fn times_read_like_intl_relative() {
        let now = super::super::time::parse_ms("2026-10-27T12:00:00Z").unwrap();
        let at = |value: &str, english| relative_date(Some(value), now, english);
        assert_eq!(at("2026-10-27T11:59:50Z", false), "há 1 minuto");
        assert_eq!(at("2026-10-27T11:30:00Z", false), "há 30 minutos");
        assert_eq!(at("2026-10-27T09:00:00Z", true), "3 hours ago");
        assert_eq!(at("2026-10-26T10:00:00Z", false), "ontem");
        assert_eq!(at("2026-10-24T10:00:00Z", true), "3 days ago");
        assert_eq!(relative_date(None, now, false), "");
    }
}
