//! Where each project of a multi-project task is on its way to production
//! (`docs/mockups/entrega-por-projeto.html`, local): one line per project in
//! the code column, the state of the one that most needs the person in the
//! task list, what "Entregar os N" takes, and when the whole task is done.
//! The steps are the rail's own (`delivery_rail`).

use dcc_core::domain::workspace_git::{WorkspaceGitStatusOutput, WorkspacePrStatusOutput};

use super::delivery_rail::{RailInput, Standing, rail};
use super::git_watch::{DiffTotals, GitSnapshot};
use super::recap::{diff_totals, resolve_commit_mode};

/// What the person does about a project, the most pressing first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Need {
    /// It stopped: a failure, a conflict, a change asked for.
    Stopped,
    /// The next step is the person's.
    Step,
    /// Ready for production.
    Ready,
    /// On its way: nothing to do now.
    Waiting,
    Delivered,
    Nothing,
}

/// One project's delivery as last read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectDelivery {
    /// None until its checkout and its pull request were read.
    pub standing: Option<Standing>,
    /// Files to commit, or commits to send.
    pub count: u32,
    /// Files with uncommitted work.
    pub changes: u32,
    /// The uncommitted lines, else what its branch changes.
    pub additions: u32,
    pub deletions: u32,
    /// Its own pull request: number and link.
    pub request: Option<(u32, Option<String>)>,
    pub request_open: bool,
    pub merged_at: Option<String>,
    /// "PR", or "MR" on GitLab.
    pub request_label: &'static str,
    pub has_remote: bool,
}

/// The pull request opened from this branch: a fresh worktree may sit on a
/// commit an older one points at.
fn own_request<'a>(
    branch: &str,
    pr: Option<&'a WorkspacePrStatusOutput>,
) -> Option<&'a WorkspacePrStatusOutput> {
    pr.filter(|pr| pr.number.is_some()).filter(|pr| {
        pr.head_branch
            .as_deref()
            .map(str::trim)
            .is_none_or(|head| head.is_empty() || head == branch.trim())
    })
}

/// The pull request the project's work is in. One already merged is behind
/// what was changed after it: that needs a commit and a request of its own,
/// and the task waits for it.
pub fn current_request<'a>(
    git: Option<&WorkspaceGitStatusOutput>,
    pr: Option<&'a WorkspacePrStatusOutput>,
) -> Option<&'a WorkspacePrStatusOutput> {
    let more = git.is_some_and(|git| {
        !git.staged.is_empty() || !git.unstaged.is_empty() || git.ahead_of_remote_count > 0
    });
    pr.filter(|pr| {
        let merged = pr
            .state
            .as_deref()
            .is_some_and(|state| state.eq_ignore_ascii_case("merged"));
        !(merged && more)
    })
}

/// `branch`: the project's, while its checkout names none.
pub fn of(branch: &str, snapshot: &GitSnapshot) -> ProjectDelivery {
    let git = snapshot.git.as_ref();
    let label = if snapshot.pr.as_ref().and_then(|pr| pr.provider.as_deref()) == Some("gitlab") {
        "MR"
    } else {
        "PR"
    };
    let (Some(git), Some(_), Some(_)) = (git, snapshot.pr_at, snapshot.diff_at) else {
        return ProjectDelivery {
            request_label: label,
            ..ProjectDelivery::default()
        };
    };
    let branch = snapshot.current_branch().unwrap_or(branch);
    let pr = current_request(Some(git), own_request(branch, snapshot.pr.as_ref()));
    let (files, additions, deletions) = diff_totals(Some(git));
    let committed = snapshot.committed.unwrap_or_default();
    let standing = rail(
        resolve_commit_mode(branch, Some(git), pr),
        RailInput {
            changes: files,
            ahead: git.ahead_of_remote_count,
            branch_files: snapshot.committed.map(|committed| committed.files as usize),
            pr,
            review: None,
        },
    )
    .standing;
    let shown = if files > 0 {
        DiffTotals {
            files: files as u32,
            additions: additions.max(0) as u32,
            deletions: deletions.max(0) as u32,
        }
    } else {
        committed
    };
    ProjectDelivery {
        standing: Some(standing),
        count: match standing {
            Standing::ToPush => git.ahead_of_remote_count,
            _ => files as u32,
        },
        changes: files as u32,
        additions: shown.additions,
        deletions: shown.deletions,
        request: pr.and_then(|pr| Some((pr.number?, pr.url.clone()))),
        request_open: pr
            .and_then(|pr| pr.state.as_deref())
            .is_some_and(|state| state.eq_ignore_ascii_case("open")),
        merged_at: pr.and_then(|pr| pr.merged_at.clone()),
        request_label: label,
        has_remote: git.has_remote,
    }
}

impl ProjectDelivery {
    pub fn need(&self) -> Need {
        match self.standing {
            Some(Standing::ChecksFailed | Standing::ChangesRequested | Standing::Conflicts) => {
                Need::Stopped
            }
            Some(Standing::ToCommit | Standing::ToPush | Standing::ToRequest) => Need::Step,
            Some(Standing::ReadyToMerge) => Need::Ready,
            Some(
                Standing::Draft
                | Standing::ChecksRunning
                | Standing::AwaitingReview
                | Standing::Blocked
                | Standing::Closed,
            ) => Need::Waiting,
            Some(Standing::Merged) => Need::Delivered,
            Some(Standing::Idle) | None => Need::Nothing,
        }
    }

    /// Its next step sends it: what "Entregar os N" takes. Without a remote
    /// there is nowhere to send it.
    pub fn deliverable(&self) -> bool {
        self.need() == Need::Step && self.has_remote
    }

    pub fn unchanged(&self) -> bool {
        self.standing == Some(Standing::Idle)
    }

    /// Merged, or it never changed: the task does not wait for it. One not
    /// read yet is waited for.
    pub fn settled(&self) -> bool {
        matches!(self.standing, Some(Standing::Merged | Standing::Idle))
    }
}

/// A multi-project task is done once every project that changed is merged.
pub fn all_merged<'a>(projects: impl IntoIterator<Item = &'a ProjectDelivery>) -> bool {
    let mut merged = false;
    for project in projects {
        if !project.settled() {
            return false;
        }
        merged |= project.standing == Some(Standing::Merged);
    }
    merged
}

/// What the task list says of the whole task.
#[derive(Clone, Debug, PartialEq)]
pub enum TaskStanding {
    /// The project that most needs the person.
    One(ProjectDelivery),
    /// Several pull requests on their way.
    Requests { count: usize, label: &'static str },
}

/// None while there is nothing to say: unread, or nothing changed.
pub fn of_task(projects: &[ProjectDelivery]) -> Option<TaskStanding> {
    let first = projects
        .iter()
        .min_by_key(|project| project.need())
        .filter(|project| project.need() != Need::Nothing)?;
    let requests = projects
        .iter()
        .filter(|project| matches!(project.need(), Need::Ready | Need::Waiting))
        .filter(|project| project.request.is_some())
        .count();
    if first.need() >= Need::Ready && requests > 1 {
        return Some(TaskStanding::Requests {
            count: requests,
            label: first.request_label,
        });
    }
    Some(TaskStanding::One(first.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::workspace_git::{WorkspaceGitChangeEntry, WorkspaceGitStatusOutput};

    fn snapshot(files: usize, ahead: u32, committed: u32) -> GitSnapshot {
        GitSnapshot {
            git: Some(WorkspaceGitStatusOutput {
                staged: vec![],
                unstaged: (0..files)
                    .map(|at| WorkspaceGitChangeEntry {
                        path: format!("{at}.js"),
                        name: format!("{at}.js"),
                        absolute_path: String::new(),
                        status: "M".into(),
                        insertions: 10,
                        deletions: 1,
                    })
                    .collect(),
                staged_fingerprint: String::new(),
                current_branch: Some("dcc/frete".into()),
                ahead_of_remote_count: ahead,
                behind_of_remote_count: 0,
                conflict_count: 0,
                merge_in_progress: false,
                has_remote: true,
            }),
            pr: None,
            committed: Some(DiffTotals {
                files: committed,
                additions: committed * 5,
                deletions: 0,
            }),
            git_at: Some(1),
            pr_at: Some(1),
            diff_at: Some(1),
            imported_branch: None,
        }
    }

    fn with_pr(mut snapshot: GitSnapshot, state: &str, failing: bool) -> GitSnapshot {
        snapshot.pr = Some(WorkspacePrStatusOutput {
            provider: Some("github".into()),
            host: None,
            number: Some(41),
            title: None,
            url: Some("https://example.com/41".into()),
            head_branch: Some("dcc/frete".into()),
            base_branch: Some("main".into()),
            state: Some(state.into()),
            is_draft: false,
            mergeable: Some("MERGEABLE".into()),
            merge_state_status: Some(if failing { "UNSTABLE" } else { "CLEAN" }.into()),
            checks_failing: Some(failing),
            merged_at: None,
        });
        snapshot
    }

    fn read(snapshot: &GitSnapshot) -> ProjectDelivery {
        of("main", snapshot)
    }

    #[test]
    fn a_project_says_its_step_and_how_much_it_changes() {
        let dirty = read(&snapshot(3, 0, 2));
        assert_eq!(dirty.standing, Some(Standing::ToCommit));
        assert_eq!((dirty.count, dirty.additions, dirty.deletions), (3, 30, 3));
        assert!(dirty.deliverable());

        let unsent = read(&snapshot(0, 2, 4));
        assert_eq!(unsent.standing, Some(Standing::ToPush));
        assert_eq!((unsent.count, unsent.additions), (2, 20));

        assert!(read(&snapshot(0, 0, 0)).unchanged());

        let mut half = snapshot(3, 0, 0);
        half.pr_at = None;
        assert_eq!(read(&half).standing, None, "its pull request is unread");
        assert!(!read(&half).settled());

        let mut nowhere = snapshot(3, 0, 0);
        nowhere.git.as_mut().unwrap().has_remote = false;
        assert!(!read(&nowhere).deliverable());
    }

    #[test]
    fn a_pull_request_of_another_branch_is_not_the_projects() {
        let mut other = with_pr(snapshot(0, 0, 0), "MERGED", false);
        other.pr.as_mut().unwrap().head_branch = Some("dcc/outra".into());
        assert!(read(&other).unchanged());
        assert_eq!(read(&other).request, None);
    }

    #[test]
    fn the_task_is_done_when_every_project_that_changed_is_merged() {
        let merged = read(&with_pr(snapshot(0, 0, 1), "MERGED", false));
        let open = read(&with_pr(snapshot(0, 0, 1), "OPEN", false));
        let closed = read(&with_pr(snapshot(0, 0, 1), "CLOSED", false));
        let dirty = read(&snapshot(1, 0, 0));
        let same = read(&snapshot(0, 0, 0));
        assert!(all_merged([&merged, &same]));
        assert!(all_merged([&merged, &merged]));
        assert!(!all_merged([&merged, &open]));
        assert!(!all_merged([&merged, &closed]));
        assert!(!all_merged([&merged, &dirty]));
        assert!(!all_merged([&same, &same]), "nothing was delivered");
        assert!(!all_merged([&merged, &ProjectDelivery::default()]));
    }

    #[test]
    fn work_after_the_merge_is_waited_for() {
        let more = read(&with_pr(snapshot(1, 0, 1), "MERGED", false));
        assert_eq!(more.standing, Some(Standing::ToCommit));
        assert!(!more.request_open && !more.settled());
        let unsent = read(&with_pr(snapshot(0, 1, 1), "MERGED", false));
        assert_eq!(unsent.standing, Some(Standing::ToPush));
    }

    #[test]
    fn the_list_says_the_project_that_most_needs_the_person() {
        let failing = read(&with_pr(snapshot(0, 0, 1), "OPEN", true));
        let ready = read(&with_pr(snapshot(0, 0, 1), "OPEN", false));
        let dirty = read(&snapshot(3, 0, 0));
        let same = read(&snapshot(0, 0, 0));
        let one = |project: &ProjectDelivery| Some(TaskStanding::One(project.clone()));
        assert_eq!(failing.standing, Some(Standing::ChecksFailed));
        assert_eq!(
            of_task(&[ready.clone(), dirty.clone(), failing.clone()]),
            one(&failing)
        );
        assert_eq!(of_task(&[ready.clone(), dirty.clone()]), one(&dirty));
        assert_eq!(of_task(&[ready.clone(), same.clone()]), one(&ready));
        assert_eq!(
            of_task(&[ready.clone(), ready, same.clone()]),
            Some(TaskStanding::Requests {
                count: 2,
                label: "PR"
            })
        );
        assert_eq!(of_task(&[same, ProjectDelivery::default()]), None);
    }
}
