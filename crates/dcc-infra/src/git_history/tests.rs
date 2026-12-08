use std::path::Path;
use std::process::Command;

use dcc_core::domain::git_history::{
    CommitAction, CommitActionOutcome, CommitFileStatus, GitRefKind, LogQuery, LogScope,
    RefusedReason,
};

use super::*;

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn commit(root: &Path, author: &str, message: &str) -> String {
    git(root, &["add", "-A"]);
    git(
        root,
        &[
            "-c",
            &format!("user.name={author}"),
            "commit",
            "-q",
            "-m",
            message,
        ],
    );
    git(root, &["rev-parse", "HEAD"])
}

/// main: init, a.txt grows; a task branch on top with a rename.
fn repo() -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["config", "user.email", "t@t"]);
    git(root, &["config", "user.name", "t"]);
    write(root, "a.txt", "one\ntwo\n");
    commit(root, "Giovanni", "init");
    write(root, "a.txt", "one\ntwo\nthree\n");
    commit(root, "Giovanni", "feat: three lines");
    git(root, &["tag", "v1"]);
    git(root, &["checkout", "-q", "-b", "task"]);
    write(root, "a.txt", "one\nTWO\nthree\n");
    commit(root, "Wharley", "fix: shout two");
    git(root, &["mv", "a.txt", "b.txt"]);
    commit(root, "Wharley", "refactor: rename a to b");
    let root = root.to_string_lossy().to_string();
    (dir, root)
}

#[test]
fn the_task_line_pages_with_its_refs() {
    let (_dir, root) = repo();
    let page = read_log(
        &root,
        &LogQuery {
            base: Some("main".into()),
            limit: 3,
            ..Default::default()
        },
    )
    .unwrap();
    let subjects: Vec<&str> = page.commits.iter().map(|c| c.subject.as_str()).collect();
    assert_eq!(
        subjects,
        [
            "refactor: rename a to b",
            "fix: shout two",
            "feat: three lines"
        ]
    );
    assert!(page.has_more);
    assert_eq!(page.head.as_deref(), Some(page.commits[0].sha.as_str()));
    assert!(page.commits[0]
        .refs
        .iter()
        .any(|r| r.kind == GitRefKind::Head && r.name == "task"));
    let third = &page.commits[2].refs;
    assert!(third
        .iter()
        .any(|r| r.kind == GitRefKind::Branch && r.name == "main"));
    assert!(third
        .iter()
        .any(|r| r.kind == GitRefKind::Tag && r.name == "v1"));
    let rest = read_log(
        &root,
        &LogQuery {
            skip: 3,
            limit: 3,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(rest.commits.len(), 1);
    assert!(!rest.has_more);
}

#[test]
fn every_branch_shows_work_the_task_does_not_have() {
    let (dir, root) = repo();
    git(dir.path(), &["checkout", "-q", "-b", "other", "main"]);
    write(dir.path(), "c.txt", "c");
    commit(dir.path(), "Giovanni", "feat: other work");
    git(dir.path(), &["checkout", "-q", "task"]);
    let task = read_log(&root, &LogQuery::default()).unwrap();
    assert!(!task.commits.iter().any(|c| c.subject == "feat: other work"));
    let all = read_log(
        &root,
        &LogQuery {
            scope: LogScope::All,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(all.commits.iter().any(|c| c.subject == "feat: other work"));
}

#[test]
fn a_file_history_follows_its_rename_and_search_finds_by_any_field() {
    let (_dir, root) = repo();
    let file = read_log(
        &root,
        &LogQuery {
            path: Some("b.txt".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(file.commits.len(), 4, "the rename and the a.txt commits");
    let search = |text: &str| {
        read_log(
            &root,
            &LogQuery {
                search: Some(text.into()),
                ..Default::default()
            },
        )
        .unwrap()
        .commits
        .into_iter()
        .map(|c| c.subject)
        .collect::<Vec<_>>()
    };
    assert_eq!(search("SHOUT"), ["fix: shout two"]);
    assert_eq!(search("giovanni").len(), 2, "by author");
    let sha = file.commits[3].sha[..7].to_string();
    assert_eq!(search(&sha), ["init"]);
    assert!(search("nothing like this").is_empty());
}

#[test]
fn a_commit_lists_its_files_and_both_sides() {
    let (_dir, root) = repo();
    let head = read_log(&root, &LogQuery::default()).unwrap().commits;
    let rename = read_commit(&root, &head[0].sha).unwrap();
    assert_eq!(rename.files.len(), 1);
    assert_eq!(rename.files[0].status, CommitFileStatus::Renamed);
    assert_eq!(rename.files[0].old_path.as_deref(), Some("a.txt"));
    let fix = read_commit(&root, &head[1].sha).unwrap();
    assert_eq!(fix.files[0].additions, Some(1));
    assert_eq!(fix.files[0].deletions, Some(1));
    let texts = read_commit_file(&root, &head[1].sha, "a.txt", None).unwrap();
    assert_eq!(texts.original, "one\ntwo\nthree\n");
    assert_eq!(texts.modified, "one\nTWO\nthree\n");
    let init = read_commit(&root, &head[3].sha).unwrap();
    assert_eq!(
        init.files[0].status,
        CommitFileStatus::Added,
        "a root commit"
    );
    assert!(read_commit(&root, "--all").is_err());
}

#[test]
fn blame_marks_what_is_not_committed_and_goes_back_a_commit() {
    let (_dir, root) = repo();
    let blame = read_blame(&root, "b.txt", Some("one\nTWO\nthree\nfour\n"), None).unwrap();
    let who = |line| {
        let sha = blame.hunk_at(line).unwrap().sha.clone();
        sha.map(|sha| blame.commit(&sha).unwrap().summary.clone())
    };
    assert_eq!(who(1).as_deref(), Some("init"));
    assert_eq!(who(2).as_deref(), Some("fix: shout two"));
    assert_eq!(who(3).as_deref(), Some("feat: three lines"));
    assert_eq!(who(4), None, "typed in the editor");
    assert_eq!(blame.orig_line(3), Some(3));
    let fix = blame
        .commits
        .iter()
        .find(|c| c.summary == "fix: shout two")
        .unwrap();
    assert_eq!(fix.author, "Wharley");
    let previous = fix.previous.clone().expect("a commit before it");
    let before = read_blame(&root, &previous.path, None, Some(&previous.sha)).unwrap();
    let line_two = before.hunk_at(2).unwrap().sha.clone().unwrap();
    assert_eq!(before.commit(&line_two).unwrap().summary, "init");
}

#[test]
fn actions_land_conflict_refuse_or_find_nothing() {
    let (dir, root) = repo();
    let commits = read_log(&root, &LogQuery::default()).unwrap().commits;
    let fix = commits[1].sha.clone();
    // Uncommitted work refuses.
    write(dir.path(), "b.txt", "dirty\n");
    assert_eq!(
        run_commit_action(&root, &fix, CommitAction::Revert).unwrap(),
        CommitActionOutcome::Refused {
            reason: RefusedReason::DirtyTree
        }
    );
    git(dir.path(), &["checkout", "--", "b.txt"]);
    // Reverting the fix lands a new commit.
    let CommitActionOutcome::Landed { sha } =
        run_commit_action(&root, &fix, CommitAction::Revert).unwrap()
    else {
        panic!("revert should land");
    };
    assert_eq!(git(dir.path(), &["rev-parse", "HEAD"]), sha);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("b.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
    // Picking a commit already in the task applies nothing.
    let feat = commits[2].sha.clone();
    assert_eq!(
        run_commit_action(&root, &feat, CommitAction::CherryPick).unwrap(),
        CommitActionOutcome::Empty
    );
    // On main, the fix conflicts with a change to the same line.
    git(dir.path(), &["checkout", "-q", "main"]);
    write(dir.path(), "a.txt", "one\nTwo!\nthree\n");
    commit(dir.path(), "Giovanni", "fix: two differently");
    let CommitActionOutcome::Conflicted { files } =
        run_commit_action(&root, &fix, CommitAction::CherryPick).unwrap()
    else {
        panic!("cherry-pick should conflict");
    };
    assert_eq!(files, ["a.txt"]);
    assert_eq!(
        run_commit_action(&root, &fix, CommitAction::CherryPick).unwrap(),
        CommitActionOutcome::Refused {
            reason: RefusedReason::OperationInProgress
        }
    );
    abort_commit_action(&root, CommitAction::CherryPick).unwrap();
    assert_eq!(git(dir.path(), &["status", "--porcelain"]), "");
}

#[test]
fn a_merge_commit_is_refused_and_a_branch_lands_at_a_commit() {
    let (dir, root) = repo();
    git(dir.path(), &["checkout", "-q", "main"]);
    git(
        dir.path(),
        &["merge", "-q", "--no-ff", "-m", "merge task", "task"],
    );
    let merge = git(dir.path(), &["rev-parse", "HEAD"]);
    git(dir.path(), &["checkout", "-q", "task"]);
    assert_eq!(
        run_commit_action(&root, &merge, CommitAction::Revert).unwrap(),
        CommitActionOutcome::Refused {
            reason: RefusedReason::MergeCommit
        }
    );
    create_branch(&root, "from-merge", &merge).unwrap();
    assert_eq!(git(dir.path(), &["rev-parse", "from-merge"]), merge);
    assert!(create_branch(&root, "-D", &merge).is_err());
    assert!(create_branch(&root, "bad..name", &merge).is_err());
}

#[test]
fn head_and_how_far_the_task_is_past_its_base() {
    let (dir, root) = repo();
    assert_eq!(
        read_head(&root),
        Some(git(dir.path(), &["rev-parse", "HEAD"]))
    );
    assert_eq!(commits_ahead(&root, "main"), Some(2));
    assert_eq!(commits_ahead(&root, "nope"), None);
    assert_eq!(commits_ahead(&root, "--all"), None);
    let empty = tempfile::tempdir().unwrap();
    git(empty.path(), &["init", "-q"]);
    assert_eq!(read_head(&empty.path().to_string_lossy()), None);
}

#[test]
fn a_new_task_starts_at_the_commit_unless_it_has_changes() {
    let (dir, root) = repo();
    let first = git(dir.path(), &["rev-parse", "main~1"]);
    start_at(&root, &first).unwrap();
    assert_eq!(read_head(&root), Some(first.clone()));
    assert_eq!(git(dir.path(), &["branch", "--show-current"]), "");
    write(dir.path(), "a.txt", "changed\n");
    assert!(start_at(&root, &git(dir.path(), &["rev-parse", "main"])).is_err());
    assert!(start_at(&root, "--orphan").is_err());
}

#[test]
fn a_resolved_conflict_finishes_and_markers_keep_it_stopped() {
    let (dir, root) = repo();
    let fix = read_log(&root, &LogQuery::default()).unwrap().commits[1]
        .sha
        .clone();
    git(dir.path(), &["checkout", "-q", "main"]);
    write(dir.path(), "a.txt", "one\nTwo!\nthree\n");
    commit(dir.path(), "Giovanni", "fix: two differently");
    let before = git(dir.path(), &["rev-parse", "HEAD"]);
    assert!(matches!(
        run_commit_action(&root, &fix, CommitAction::CherryPick).unwrap(),
        CommitActionOutcome::Conflicted { .. }
    ));
    assert_eq!(
        finish_commit_action(&root, CommitAction::CherryPick).unwrap(),
        CommitActionOutcome::Conflicted {
            files: vec!["a.txt".into()]
        }
    );
    write(dir.path(), "a.txt", "one\nTWO!\nthree\n");
    let CommitActionOutcome::Landed { sha } =
        finish_commit_action(&root, CommitAction::CherryPick).unwrap()
    else {
        panic!("the resolved pick should land");
    };
    assert_ne!(sha, before);
    assert_eq!(git(dir.path(), &["rev-parse", "HEAD~1"]), before);
    assert_eq!(git(dir.path(), &["status", "--porcelain"]), "");
}
