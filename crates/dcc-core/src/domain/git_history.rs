//! B5: a task's git history ("Histórico" in the code column), one commit
//! opened on the stage, a file's blame in the editor, and the actions on a
//! commit (cherry-pick, revert, a branch here). Read by `dcc-infra`'s
//! `git_history`, served over `/api/v1/workspaces/git/history/*`.

use serde::{Deserialize, Serialize};

/// What a ref is, for its chip's color.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitRefKind {
    /// Where `HEAD` is (the branch checked out, or a detached head).
    Head,
    Branch,
    Remote,
    Tag,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitRef {
    /// Short name (`main`, `origin/main`, `v2.14.0`).
    pub name: String,
    pub kind: GitRefKind,
}

/// One commit of a page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogCommit {
    pub sha: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    /// Author time, unix seconds.
    pub at: i64,
    pub subject: String,
    #[serde(default)]
    pub refs: Vec<GitRef>,
}

/// Which history a page walks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogScope {
    /// `HEAD`, its upstream and the task's base branch.
    #[default]
    Task,
    /// Every branch, remote branch and tag.
    All,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogQuery {
    #[serde(default)]
    pub scope: LogScope,
    /// The task's base branch (`main`), for the task scope.
    #[serde(default)]
    pub base: Option<String>,
    /// One file's history (`--follow`).
    #[serde(default)]
    pub path: Option<String>,
    /// Message, author or hash. A search answers one flat list, newest first.
    #[serde(default)]
    pub search: Option<String>,
    #[serde(default)]
    pub skip: usize,
    #[serde(default)]
    pub limit: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogPage {
    pub commits: Vec<LogCommit>,
    /// Another page follows.
    pub has_more: bool,
    /// `HEAD`'s commit, so the list knows when to read again.
    #[serde(default)]
    pub head: Option<String>,
}

/// How a file changed in a commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitFileStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitFile {
    pub path: String,
    /// The path before a rename or copy.
    #[serde(default)]
    pub old_path: Option<String>,
    pub status: CommitFileStatus,
    /// `None` for a binary file.
    #[serde(default)]
    pub additions: Option<u32>,
    #[serde(default)]
    pub deletions: Option<u32>,
}

/// One commit, opened on the stage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitDetail {
    pub commit: LogCommit,
    /// The message after the subject.
    pub body: String,
    /// Against the first parent (the whole tree for a root commit).
    pub files: Vec<CommitFile>,
}

/// Both sides of one file in a commit, for the diff.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitFileTexts {
    pub original: String,
    pub modified: String,
    /// Not text (or too big): no diff.
    #[serde(default)]
    pub binary: bool,
}

/// The commit behind some lines of a blame.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlameCommit {
    pub sha: String,
    pub author: String,
    pub email: String,
    pub at: i64,
    pub summary: String,
    /// The commit and path before it, for "blame antes deste commit".
    #[serde(default)]
    pub previous: Option<BlamePrevious>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlamePrevious {
    pub sha: String,
    pub path: String,
}

/// A run of lines from one commit. Lines are 1-based.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlameHunk {
    pub start: u32,
    pub count: u32,
    /// Where the hunk starts in the commit that wrote it (its file then).
    #[serde(default)]
    pub orig_start: u32,
    /// `None`: not committed yet.
    #[serde(default)]
    pub sha: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Blame {
    pub hunks: Vec<BlameHunk>,
    pub commits: Vec<BlameCommit>,
}

impl Blame {
    /// The hunk a 1-based line falls in.
    pub fn hunk_at(&self, line: u32) -> Option<&BlameHunk> {
        self.hunks
            .iter()
            .find(|hunk| line >= hunk.start && line < hunk.start + hunk.count)
    }

    /// Where a 1-based line was in the commit that wrote it.
    pub fn orig_line(&self, line: u32) -> Option<u32> {
        self.hunk_at(line)
            .map(|hunk| hunk.orig_start + (line - hunk.start))
    }

    pub fn commit(&self, sha: &str) -> Option<&BlameCommit> {
        self.commits.iter().find(|commit| commit.sha == sha)
    }
}

/// An action on a commit, in the task's checkout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitAction {
    CherryPick,
    Revert,
}

/// Why an action did not run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefusedReason {
    /// Uncommitted changes in the task.
    DirtyTree,
    /// A merge, rebase, cherry-pick or revert is already under way.
    OperationInProgress,
    /// A merge commit: which side to take is a choice of its own.
    MergeCommit,
}

/// How an action came out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum CommitActionOutcome {
    /// A new commit in the task.
    Landed {
        sha: String,
    },
    /// Stopped with conflicts in these files; the operation waits.
    Conflicted {
        files: Vec<String>,
    },
    Refused {
        reason: RefusedReason,
    },
    /// The change is already in the task: nothing to apply.
    Empty,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_finds_its_hunk_and_commit() {
        let blame = Blame {
            hunks: vec![
                BlameHunk {
                    start: 1,
                    count: 3,
                    orig_start: 1,
                    sha: Some("a".into()),
                },
                BlameHunk {
                    start: 4,
                    count: 1,
                    orig_start: 4,
                    sha: None,
                },
            ],
            commits: vec![BlameCommit {
                sha: "a".into(),
                author: "W".into(),
                email: "w@x".into(),
                at: 1,
                summary: "s".into(),
                previous: None,
            }],
        };
        assert_eq!(blame.hunk_at(3).and_then(|h| h.sha.as_deref()), Some("a"));
        assert_eq!(blame.hunk_at(4).map(|h| h.sha.is_none()), Some(true));
        assert!(blame.hunk_at(5).is_none());
        assert!(blame.commit("a").is_some());
    }

    #[test]
    fn outcomes_say_what_happened_by_name() {
        let json = serde_json::to_string(&CommitActionOutcome::Refused {
            reason: RefusedReason::DirtyTree,
        })
        .unwrap();
        assert_eq!(json, r#"{"outcome":"refused","reason":"dirty_tree"}"#);
    }
}
