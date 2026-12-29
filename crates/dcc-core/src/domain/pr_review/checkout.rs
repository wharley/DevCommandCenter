//! The whole review reads the pull request itself: its code at the commit
//! under review and every file's patch, in a folder of its own the server
//! makes for the run and removes after it. What the request carries of the
//! patches is a head start, never the limit of what can be judged.

use serde::{Deserialize, Serialize};
use specta::Type;

use super::agent::checkout_prompt;
use super::hub::{Detail, Item};

/// In the review's folder: the pull request's code. The agent starts one
/// level above it, so nothing the pull request brings (agent settings,
/// hooks, connectors) is taken as its own configuration.
pub const CODE_DIR: &str = "code";
/// In the review's folder: `<path>.patch` for every changed file.
pub const PATCHES_DIR: &str = "patches";

/// The pull request a review reads from its own folder. The run's plain
/// prompt, with the patches that fit, stays for when the folder cannot be
/// made (no network, a commit that is gone).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PullRequestToRead {
    /// `github` | `gitlab`
    pub provider: String,
    pub number: u32,
    pub base_branch: String,
    /// The commit whose patches were read; the newest when it is not known.
    #[serde(default)]
    pub head_sha: Option<String>,
    #[serde(default)]
    pub forge_login: Option<String>,
    /// What the agent is asked when it has the folder.
    pub prompt: String,
    /// What was said on the pull request (`history`), for the folder.
    #[serde(default)]
    pub history: String,
    /// Changes when someone else says something, or the rules do: an
    /// earlier answer is not given again then.
    #[serde(default)]
    pub talk: String,
    /// The person asked for something in particular: always a new reading.
    #[serde(default)]
    pub asked: bool,
    /// How its checks were at that commit.
    #[serde(default)]
    pub checks: super::checks::ChecksSeen,
}

impl PullRequestToRead {
    /// None when its base is not known: there is nothing to compare with.
    pub fn of(item: &Item, detail: &Detail, instruction: &str, rules: &str) -> Option<Self> {
        let base_branch = match item.base_branch.trim() {
            "" => detail.base_branch.as_deref().unwrap_or_default().trim(),
            base => base,
        };
        if base_branch.is_empty() || item.number == 0 {
            return None;
        }
        Some(Self {
            provider: item.provider.clone(),
            number: item.number,
            base_branch: base_branch.to_string(),
            head_sha: detail
                .merge_capabilities
                .as_ref()
                .and_then(|merge| merge.head_sha.clone()),
            forge_login: item.forge_login.clone(),
            prompt: checkout_prompt(item, detail, instruction, rules),
            history: super::history::said(detail),
            talk: super::history::talk(detail, item.forge_login.as_deref(), rules),
            asked: !instruction.trim().is_empty(),
            checks: super::checks::seen(detail),
        })
    }

    /// Where the forge keeps the pull request's head, a fork's too.
    pub fn head_ref(&self) -> String {
        match self.provider.as_str() {
            "gitlab" => format!("refs/merge-requests/{}/head", self.number),
            _ => format!("refs/pull/{}/head", self.number),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_review_asked_by_link_takes_the_base_from_the_read() {
        let item = Item {
            provider: "github".into(),
            number: 7,
            ..Item::default()
        };
        let mut detail = Detail::default();
        assert_eq!(PullRequestToRead::of(&item, &detail, "", ""), None);
        detail.base_branch = Some("develop".into());
        let read = PullRequestToRead::of(&item, &detail, "", "").unwrap();
        assert_eq!(read.base_branch, "develop");
        assert_eq!(read.head_ref(), "refs/pull/7/head");
        let gitlab = PullRequestToRead {
            provider: "gitlab".into(),
            ..read
        };
        assert_eq!(gitlab.head_ref(), "refs/merge-requests/7/head");
    }
}
