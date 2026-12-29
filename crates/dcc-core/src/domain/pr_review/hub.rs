//! A pull request as the forge says it: the hub's item, and its detail with
//! the patches, the conversations, the reviews and the commits. Read by the
//! app from its server, and by the server itself.

use serde::{Deserialize, Serialize};

use super::code::{File, InlineComment, ReviewCapabilities};

/// `PullRequestHubActor`
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Actor {
    pub login: String,
    pub name: Option<String>,
    pub avatar_url: Option<String>,
}

/// `PullRequestHubItem`
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Item {
    pub id: String,
    /// `github` | `gitlab`
    pub provider: String,
    pub project_id: String,
    pub repository_name: String,
    pub repository_root: String,
    pub forge_login: Option<String>,
    pub number: u32,
    pub title: String,
    pub body: Option<String>,
    pub url: String,
    pub author: Option<Actor>,
    pub head_branch: String,
    pub base_branch: String,
    pub is_draft: bool,
    /// GitHub's decision on it: `approved`, `changes_requested`,
    /// `review_required`; none without required reviews.
    pub review_decision: Option<String>,
    pub review_requested_for_viewer: bool,
    pub created_by_viewer: bool,
    pub reviewers: Vec<Actor>,
    pub additions: Option<u64>,
    pub deletions: Option<u64>,
    pub comment_count: u64,
    /// `success` | `failure` | `pending` | …
    pub checks_state: String,
    pub updated_at: Option<String>,
    pub linked_workspace_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Check {
    pub name: String,
    pub state: String,
    /// Its page on the forge or the CI.
    pub details_url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Comment {
    pub id: String,
    pub body: String,
    pub author: Option<Actor>,
    pub created_at: Option<String>,
}

/// `PullRequestHubMergeCapabilities`
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MergeCapabilities {
    /// `merge` | `squash` | `rebase`
    pub allowed_methods: Vec<String>,
    pub viewer_can_merge: bool,
    pub mergeable: Option<String>,
    pub head_sha: Option<String>,
    /// GitHub's own verdict: `CLEAN`, `BLOCKED`, `BEHIND`, `UNSTABLE`…
    pub merge_state_status: Option<String>,
    /// The repository lets GitHub merge it when it becomes ready.
    pub allow_auto_merge: bool,
    /// "Merge when ready" is on for it.
    pub auto_merge_enabled: bool,
    /// Its branch can be deleted after the merge (not a fork's).
    pub can_delete_branch: bool,
}

/// `PullRequestHubDetailOutput`, what the summary reads.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Detail {
    /// None from a desktop that does not say.
    pub title: Option<String>,
    pub body: Option<String>,
    pub comments: Vec<Comment>,
    pub checks: Vec<Check>,
    /// GitHub only.
    pub merge_capabilities: Option<MergeCapabilities>,
    /// With `includeCode`: the files and their patches.
    pub files: Vec<File>,
    pub inline_comments: Vec<InlineComment>,
    pub review_capabilities: Option<ReviewCapabilities>,
    /// GitHub only: who reviewed, and when.
    pub reviews: Vec<Review>,
    /// GitHub only: the commits, oldest first.
    pub commits: Vec<Commit>,
    /// `open`, `merged` or `closed`; none from a desktop that does not say.
    pub state: Option<String>,
    /// The paths it changed, without the patches.
    pub changed_paths: Vec<String>,
    /// The branch it goes into; none from a desktop that does not say.
    pub base_branch: Option<String>,
}

impl Detail {
    /// Merged or closed: nothing left to review. Open when the desktop
    /// does not say.
    pub fn settled(&self) -> bool {
        matches!(self.state.as_deref(), Some("merged" | "closed"))
    }

    /// `item` with its title, when it came without one: a pull request
    /// known by its link only.
    pub fn named(&self, item: Item) -> Item {
        match &self.title {
            Some(title) if item.title.is_empty() => Item {
                title: title.clone(),
                ..item
            },
            _ => item,
        }
    }
}

/// `PullRequestHubReview`
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Review {
    pub author: Option<Actor>,
    pub state: String,
    pub submitted_at: Option<String>,
    /// What the reviewer wrote with it, when anything.
    pub body: String,
}

/// `PullRequestHubCommit`
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Commit {
    pub oid: String,
    pub headline: String,
    pub committed_date: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_without_a_title_takes_the_one_read() {
        let read = Detail {
            title: Some("Fix login".into()),
            ..Detail::default()
        };
        assert_eq!(read.named(Item::default()).title, "Fix login");
        let known = Item {
            title: "Known".into(),
            ..Item::default()
        };
        assert_eq!(read.named(known).title, "Known");
        assert_eq!(Detail::default().named(Item::default()).title, "");
    }

    #[test]
    fn a_merged_or_closed_pull_request_has_nothing_left_to_review() {
        let detail = |state: Option<&str>| Detail {
            state: state.map(str::to_string),
            ..Detail::default()
        };
        assert!(detail(Some("merged")).settled());
        assert!(detail(Some("closed")).settled());
        assert!(!detail(Some("open")).settled());
        // An older desktop does not say: reviewed as before.
        assert!(!detail(None).settled());
    }
}
