//! Git and pull-request state of every open task, refreshed on the desktop's
//! rail cadence (git 30s, PR and branch diff 60s), and the blockers "Needs
//! you" derives from it. Blocking: call `refresh` off the UI thread.

use std::collections::HashMap;
use std::path::Path;

use dcc_core::domain::attention::{
    BlockerFirstSeen, PrSnapshot, WorkspaceBlocker, WorkspaceBlockerKind, classify_git_blockers,
    pull_request_branch,
};
use dcc_core::domain::workspace_git::{
    WorkspaceGitBranchDiffOutput, WorkspaceGitStatusOutput, WorkspacePrStatusOutput,
};
use dcc_infra::workspace_git::{
    read_rail_git_status, workspace_git_branch_diff, workspace_pr_status,
};

use super::checkout_reads::CheckoutReads;
use super::task_place::TaskPlace;

const GIT_EVERY_MS: i64 = 30_000;
/// The projects of the task on screen, listed in its code column.
const SHOWN_GIT_EVERY_MS: i64 = 10_000;
const PR_EVERY_MS: i64 = 60_000;
/// A machine's task that is not on screen: each read is a trip there, and
/// the pull request a forge call of its own.
const MACHINE_GIT_EVERY_MS: i64 = 60_000;
const MACHINE_PR_EVERY_MS: i64 = 120_000;
const DIFF_EVERY_MS: i64 = 60_000;

/// The files a diff changes and their lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiffTotals {
    pub files: u32,
    pub additions: u32,
    pub deletions: u32,
}

impl DiffTotals {
    pub fn of(diff: &WorkspaceGitBranchDiffOutput) -> Self {
        Self {
            files: diff.changes.len() as u32,
            additions: diff.changes.iter().map(|change| change.insertions).sum(),
            deletions: diff.changes.iter().map(|change| change.deletions).sum(),
        }
    }
}

/// What the rail knows about one task's checkout.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GitSnapshot {
    pub git: Option<WorkspaceGitStatusOutput>,
    pub pr: Option<WorkspacePrStatusOutput>,
    /// What the branch committed against its base, once asked for.
    pub committed: Option<DiffTotals>,
    pub git_at: Option<i64>,
    pub pr_at: Option<i64>,
    pub diff_at: Option<i64>,
    /// `Watched::imported_branch`.
    pub imported_branch: Option<String>,
}

impl GitSnapshot {
    /// No local change and nothing to push.
    pub fn is_clean(&self) -> bool {
        self.git.as_ref().is_some_and(|git| {
            git.staged.is_empty() && git.unstaged.is_empty() && git.ahead_of_remote_count == 0
        })
    }

    pub fn current_branch(&self) -> Option<&str> {
        self.git
            .as_ref()
            .and_then(|git| git.current_branch.as_deref())
    }
}

/// One open task to watch.
#[derive(Clone, Debug)]
pub struct Watched {
    pub id: String,
    /// The worktree, or the project root for a task without one.
    pub root: String,
    pub branch: String,
    /// The pull request's branch, for a task opened from one.
    pub imported_branch: Option<String>,
    /// The desktop asks for the branch diff only for a task whose agent
    /// finished, with a clean checkout and no PR: "ready to open a PR?".
    pub finished_turn: bool,
    /// A project of a multi-project task: its branch counts whatever its
    /// state is, since each project says where its delivery stands.
    pub project: bool,
    /// Its task is the one on screen.
    pub shown: bool,
}

fn due(at: Option<i64>, every: i64, now: i64) -> bool {
    at.is_none_or(|at| now - at >= every)
}

/// How many checkouts are read at once (each may wait on the forge CLI).
const PARALLEL: usize = 8;

/// Polls a future whose work all blocks, so it finishes in one poll. The
/// forge code runs its own `block_on` inside, which `futures::block_on`
/// here would nest (and panic).
pub(crate) fn run_blocking<F: std::future::Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
        std::thread::yield_now();
    }
}

/// Whether `refresh_one` would read anything for this task now; when not,
/// the task gets no thread of its own this wake.
fn needs_read(task: &Watched, snapshot: Option<&GitSnapshot>, now: i64) -> bool {
    let Some(snapshot) = snapshot else {
        return true;
    };
    due(snapshot.git_at, git_every(task), now)
        || due(snapshot.pr_at, pr_every(task), now)
        || (wants_diff(task, snapshot) && due(snapshot.diff_at, diff_every(task), now))
}

fn git_every(task: &Watched) -> i64 {
    if task.project && task.shown {
        SHOWN_GIT_EVERY_MS
    } else if far(task) {
        MACHINE_GIT_EVERY_MS
    } else {
        GIT_EVERY_MS
    }
}

fn pr_every(task: &Watched) -> i64 {
    if far(task) {
        MACHINE_PR_EVERY_MS
    } else {
        PR_EVERY_MS
    }
}

/// A one-project task of a machine that is not on screen.
fn far(task: &Watched) -> bool {
    !task.project && !task.shown && TaskPlace::machine_of(&task.root).is_some()
}

/// A project's branch is read with its status: apart, a commit just sent
/// would for a while look like a project without changes, which its task
/// does not wait for.
fn diff_every(task: &Watched) -> i64 {
    if task.project {
        git_every(task)
    } else {
        DIFF_EVERY_MS
    }
}

fn wants_diff(task: &Watched, snapshot: &GitSnapshot) -> bool {
    if task.project {
        return snapshot.git.is_some();
    }
    task.finished_turn
        && snapshot.is_clean()
        && snapshot.pr.as_ref().is_some_and(|pr| pr.number.is_none())
}

/// A checkout of this Mac, or of the machine that has it.
enum Reader<'a> {
    Here(&'a Path, &'a str),
    Machine(CheckoutReads),
}

impl Reader<'_> {
    fn status(&self) -> Result<WorkspaceGitStatusOutput, String> {
        match self {
            Self::Here(_, root) => read_rail_git_status(root),
            Self::Machine(reads) => reads.status(),
        }
    }

    fn pull_request(&self, branch: String) -> Option<WorkspacePrStatusOutput> {
        match self {
            Self::Here(db_path, root) => {
                run_blocking(workspace_pr_status(db_path, root, Some(branch), None)).ok()
            }
            Self::Machine(reads) => run_blocking(reads.delivery(Some(branch)))
                .ok()
                .and_then(|delivery| delivery.pull_request),
        }
    }

    fn committed(&self) -> Option<DiffTotals> {
        let diff = match self {
            Self::Here(db_path, root) => run_blocking(workspace_git_branch_diff(db_path, root)),
            Self::Machine(reads) => run_blocking(reads.branch_diff()),
        }
        .ok()?;
        Some(DiffTotals::of(&diff))
    }
}

/// None while the checkout cannot be read: its folder is gone, or its
/// machine does not answer (what was last read of it stays).
fn reader<'a>(db_path: &'a Path, task: &'a Watched) -> Option<Reader<'a>> {
    let root = task.root.as_str();
    let place = TaskPlace::of(root, None)?;
    match &place.machine {
        None => Path::new(root)
            .is_dir()
            .then_some(Reader::Here(db_path, root)),
        Some(machine) => (super::machine_lists::reach(machine)
            == Some(super::machine_lists::Reach::Online))
        .then(|| CheckoutReads::at(&place, db_path.to_path_buf()).ok())
        .flatten()
        .map(Reader::Machine),
    }
}

fn refresh_one(
    reader: &Reader,
    task: &Watched,
    mut snapshot: GitSnapshot,
    now: i64,
) -> GitSnapshot {
    snapshot.imported_branch.clone_from(&task.imported_branch);
    if due(snapshot.git_at, git_every(task), now) {
        if let Ok(git) = reader.status() {
            if task.project && snapshot.git.as_ref() != Some(&git) {
                // Committed, sent, changed: what was read before is old.
                snapshot.pr_at = None;
                snapshot.diff_at = None;
            }
            snapshot.git = Some(git);
        }
        snapshot.git_at = Some(now);
    }
    // A machine that did not say its branch: the task's own may be the base,
    // whose pull request is not the task's.
    let branch_known = snapshot.git.is_some() || matches!(reader, Reader::Here(..));
    if branch_known && due(snapshot.pr_at, pr_every(task), now) {
        let branch = snapshot
            .current_branch()
            .unwrap_or(&task.branch)
            .to_string();
        if let Some(pr) = reader.pull_request(branch) {
            snapshot.pr = Some(pr);
        }
        snapshot.pr_at = Some(now);
    }
    if wants_diff(task, &snapshot) && due(snapshot.diff_at, diff_every(task), now) {
        if let Some(committed) = reader.committed() {
            snapshot.committed = Some(committed);
        }
        snapshot.diff_at = Some(now);
    }
    snapshot
}

/// Refreshes what is stale, several checkouts at a time, and drops tasks no
/// longer watched. `only_shown`: just the projects of the task on screen.
/// Blocking.
pub fn refresh(
    db_path: &Path,
    watched: &[Watched],
    only_shown: bool,
    mut cache: HashMap<String, GitSnapshot>,
    now: i64,
) -> HashMap<String, GitSnapshot> {
    cache.retain(|id, _| watched.iter().any(|task| &task.id == id));
    let present: Vec<(&Watched, Reader)> = watched
        .iter()
        .filter(|task| !only_shown || (task.project && task.shown))
        .filter(|task| needs_read(task, cache.get(&task.id), now))
        .filter_map(|task| Some((task, reader(db_path, task)?)))
        .collect();
    for batch in present.chunks(PARALLEL) {
        let results: Vec<(String, GitSnapshot)> = std::thread::scope(|scope| {
            let handles: Vec<_> = batch
                .iter()
                .map(|(task, reader)| {
                    let snapshot = cache.get(&task.id).cloned().unwrap_or_default();
                    scope.spawn(move || (task.id.clone(), refresh_one(reader, task, snapshot, now)))
                })
                .collect();
            handles
                .into_iter()
                .filter_map(|handle| handle.join().ok())
                .collect()
        });
        cache.extend(results);
    }
    cache
}

/// An open task and the checkouts it works in: its own, or one for each
/// project.
pub struct Open {
    pub task: String,
    pub projects: Vec<String>,
}

/// The blockers "Needs you" shows, as `workspace_attention_blockers` builds
/// them: delegated edits to review, then the checkout's git/PR state.
pub fn blockers(
    open: &[Open],
    cache: &HashMap<String, GitSnapshot>,
    review_pending: &HashMap<String, usize>,
    first_seen: &mut BlockerFirstSeen,
    now_iso: &str,
) -> Vec<WorkspaceBlocker> {
    let mut found: Vec<WorkspaceBlocker> = Vec::new();
    for Open { task: id, projects } in open {
        if let Some(count) = review_pending.get(id).filter(|count| **count > 0) {
            found.push(WorkspaceBlocker {
                workspace_id: id.clone(),
                kind: WorkspaceBlockerKind::DelegatedEditsReview,
                count: Some(*count as u64),
                since: None,
            });
        }
        for project in projects {
            let blocked = cache.get(project).and_then(blocked);
            // Two projects stopped for the same reason are one thing to say.
            if let Some((kind, count)) = blocked
                && !found
                    .iter()
                    .any(|said| said.workspace_id == *id && said.kind == kind)
            {
                found.push(WorkspaceBlocker {
                    workspace_id: id.clone(),
                    kind,
                    count,
                    since: None,
                });
            }
        }
    }
    first_seen.stamp(&mut found, now_iso);
    found
}

/// What stops this checkout, for the person to act on.
fn blocked(snapshot: &GitSnapshot) -> Option<(WorkspaceBlockerKind, Option<u64>)> {
    let git = snapshot.git.as_ref()?;
    // Like the desktop, the PR only counts once local conflicts are gone.
    let pr = snapshot
        .pr
        .as_ref()
        .filter(|_| git.conflict_count == 0 && git.current_branch.is_some())
        .map(|pr| PrSnapshot {
            checks_failing: pr.checks_failing,
            number: pr.number.map(u64::from),
            head_branch: pr.head_branch.clone(),
            state: pr.state.clone(),
            mergeable: pr.mergeable.clone(),
            merge_state_status: pr.merge_state_status.clone(),
        });
    classify_git_blockers(
        git.conflict_count,
        git.merge_in_progress,
        pull_request_branch(
            git.current_branch.as_deref(),
            snapshot.imported_branch.as_deref(),
        ),
        pr.as_ref(),
    )
}

/// What two passes read of the same checkouts: each keeps its newest.
pub fn newest(
    kept: &HashMap<String, GitSnapshot>,
    mut read: HashMap<String, GitSnapshot>,
) -> HashMap<String, GitSnapshot> {
    for (id, snapshot) in &mut read {
        if let Some(before) = kept.get(id).filter(|kept| kept.git_at > snapshot.git_at) {
            *snapshot = before.clone();
        }
    }
    read
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(conflicts: u32, pr_merge_state: Option<&str>) -> GitSnapshot {
        GitSnapshot {
            git: Some(WorkspaceGitStatusOutput {
                staged: vec![],
                unstaged: vec![],
                staged_fingerprint: String::new(),
                current_branch: Some("dcc/task".into()),
                ahead_of_remote_count: 0,
                behind_of_remote_count: 0,
                conflict_count: conflicts,
                merge_in_progress: false,
                has_remote: true,
            }),
            pr: pr_merge_state.map(|state| WorkspacePrStatusOutput {
                checks_failing: None,
                merged_at: None,
                provider: Some("github".into()),
                host: None,
                number: Some(9),
                title: None,
                url: None,
                head_branch: Some("dcc/task".into()),
                base_branch: None,
                state: Some("OPEN".into()),
                is_draft: false,
                mergeable: Some("MERGEABLE".into()),
                merge_state_status: Some(state.into()),
            }),
            ..GitSnapshot::default()
        }
    }

    #[test]
    fn blockers_come_from_git_pr_and_delegations() {
        let open = ["conflicts", "checks", "review", "clean"].map(|id| Open {
            task: id.into(),
            projects: vec![id.into()],
        });
        let cache = HashMap::from([
            ("conflicts".to_string(), snapshot(2, Some("UNSTABLE"))),
            ("checks".to_string(), snapshot(0, Some("UNSTABLE"))),
            ("clean".to_string(), snapshot(0, Some("CLEAN"))),
        ]);
        let reviews = HashMap::from([("review".to_string(), 2)]);
        let mut first_seen = BlockerFirstSeen::default();
        let found = blockers(
            &open,
            &cache,
            &reviews,
            &mut first_seen,
            "2026-10-23T12:00:00Z",
        );
        let kinds: Vec<(&str, WorkspaceBlockerKind, Option<u64>)> = found
            .iter()
            .map(|blocker| (blocker.workspace_id.as_str(), blocker.kind, blocker.count))
            .collect();
        assert_eq!(
            kinds,
            [
                ("conflicts", WorkspaceBlockerKind::Conflicts, None),
                ("checks", WorkspaceBlockerKind::ChecksFailing, Some(9)),
                (
                    "review",
                    WorkspaceBlockerKind::DelegatedEditsReview,
                    Some(2)
                ),
            ]
        );
        assert!(
            found.iter().all(|blocker| blocker.since.is_none()),
            "first pass is unstamped"
        );
    }

    #[test]
    fn untouched_entries_are_dropped_with_their_task() {
        let cache = HashMap::from([("gone".to_string(), GitSnapshot::default())]);
        let refreshed = refresh(Path::new("/nonexistent.sqlite"), &[], false, cache, 0);
        assert!(refreshed.is_empty());
    }

    #[test]
    fn a_task_opened_from_a_pull_request_shows_its_failing_checks() {
        let mut read = snapshot(0, Some("UNSTABLE"));
        read.git.as_mut().unwrap().current_branch = Some("HEAD".into());
        assert_eq!(blocked(&read), None);
        read.imported_branch = Some("dcc/task".into());
        assert_eq!(
            blocked(&read),
            Some((WorkspaceBlockerKind::ChecksFailing, Some(9)))
        );
    }

    fn watched(finished_turn: bool) -> Watched {
        Watched {
            id: "t".into(),
            root: "/nonexistent-checkout".into(),
            branch: "dcc/task".into(),
            imported_branch: None,
            finished_turn,
            project: false,
            shown: false,
        }
    }

    #[test]
    fn a_task_gets_a_read_only_when_one_of_its_cadences_is_due() {
        let now = 1_000_000;
        let task = watched(false);
        assert!(needs_read(&task, None, now));
        let fresh = GitSnapshot {
            git_at: Some(now - 5_000),
            pr_at: Some(now - 5_000),
            ..snapshot(0, Some("CLEAN"))
        };
        assert!(!needs_read(&task, Some(&fresh), now));
        let git_due = GitSnapshot {
            git_at: Some(now - GIT_EVERY_MS),
            ..fresh.clone()
        };
        assert!(needs_read(&task, Some(&git_due), now));
        let pr_due = GitSnapshot {
            pr_at: Some(now - PR_EVERY_MS),
            ..fresh.clone()
        };
        assert!(needs_read(&task, Some(&pr_due), now));

        // A finished, clean task without a PR also waits on its branch diff.
        let mut no_pr = fresh.clone();
        no_pr.pr.as_mut().unwrap().number = None;
        assert!(!needs_read(&task, Some(&no_pr), now));
        assert!(needs_read(&watched(true), Some(&no_pr), now));
        let diff_read = GitSnapshot {
            diff_at: Some(now - 5_000),
            ..no_pr
        };
        assert!(!needs_read(&watched(true), Some(&diff_read), now));
    }

    #[test]
    fn a_machines_task_is_asked_less_often_while_not_on_screen() {
        let now = 1_000_000;
        let mut task = Watched {
            root: "dcc-machine://m-1/home/dcc/checkout".into(),
            ..watched(false)
        };
        let read = GitSnapshot {
            git_at: Some(now - GIT_EVERY_MS),
            pr_at: Some(now - PR_EVERY_MS),
            ..snapshot(0, Some("CLEAN"))
        };
        assert!(!needs_read(&task, Some(&read), now));
        assert!(needs_read(&task, Some(&read), now + PR_EVERY_MS));
        task.shown = true;
        assert!(needs_read(&task, Some(&read), now));
    }

    #[test]
    fn a_projects_branch_is_read_again_with_its_status() {
        let dir = crate::test_support::git_checkout(&[("a.txt", "one\n")]);
        let run = |args: &[&str]| crate::test_support::git(dir.path(), args);
        run(&["init", "-q", "--bare", ".git/there"]);
        run(&["remote", "add", "origin", ".git/there"]);
        run(&["push", "-q", "origin", "main"]);
        run(&["checkout", "-q", "-b", "feat"]);
        std::fs::write(dir.path().join("a.txt"), "one\ntwo\n").unwrap();
        let root = dir.path().to_string_lossy().into_owned();
        let db = dir.path().join("none.sqlite");
        let task = Watched {
            root: root.clone(),
            branch: "feat".into(),
            project: true,
            shown: true,
            ..watched(false)
        };
        let reader = Reader::Here(&db, &root);
        let before = refresh_one(&reader, &task, GitSnapshot::default(), 1_000_000);
        assert_eq!(before.committed, Some(DiffTotals::default()));
        // Committed and sent between two reads, as a delivery does.
        run(&["commit", "-q", "-am", "two"]);
        run(&["push", "-q", "origin", "feat"]);
        let after = refresh_one(&reader, &task, before, 1_010_000);
        assert_eq!(after.committed.unwrap().files, 1);
        assert_eq!(after.pr_at, Some(1_010_000));
    }

    #[test]
    fn a_wake_with_nothing_due_keeps_the_cache_as_it_was() {
        let now = 1_000_000;
        let fresh = GitSnapshot {
            git_at: Some(now - 5_000),
            pr_at: Some(now - 5_000),
            ..snapshot(1, Some("DIRTY"))
        };
        let cache = HashMap::from([("t".to_string(), fresh.clone())]);
        let refreshed = refresh(
            Path::new("/nonexistent.sqlite"),
            &[watched(true)],
            false,
            cache,
            now,
        );
        assert_eq!(refreshed.get("t"), Some(&fresh));
    }
}
