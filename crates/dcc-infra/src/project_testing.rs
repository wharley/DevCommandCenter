//! How the project is tested, on disk (`dcc_core::domain::project_testing`):
//! the file the person keeps and the draft an agent leaves for them to
//! review. Writes run where the caller serialises them with agent edits (the
//! workspace's mutation queue); the agents read of it in the rules' block
//! (`project_rules::compile_rules_from`).

use std::fs;
use std::path::{Path, PathBuf};

use dcc_core::domain::project_testing::{
    self, ProjectTesting, TestingChange, TESTING_DRAFT_FILE, TESTING_FILE,
};
use serde::{Deserialize, Serialize};

/// A file longer than this is not one of ours.
const MAX_BYTES: u64 = 256 * 1024;

/// What the "Testes" tab shows of a checkout.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CheckoutTesting {
    pub testing: ProjectTesting,
    /// The agent's draft, waiting for the person.
    pub draft: Option<ProjectTesting>,
}

fn path(checkout: &str, file: &str) -> PathBuf {
    Path::new(checkout).join(file)
}

fn read(checkout: &str, file: &str) -> Option<ProjectTesting> {
    let path = path(checkout, file);
    let known = fs::symlink_metadata(&path).ok()?;
    if !known.is_file() || known.len() > MAX_BYTES {
        return None;
    }
    let testing = project_testing::parse(&fs::read_to_string(&path).ok()?);
    (!testing.is_empty()).then_some(testing)
}

pub fn load_testing(checkout: &str) -> ProjectTesting {
    read(checkout, TESTING_FILE).unwrap_or_default()
}

pub fn read_testing(checkout: &str) -> CheckoutTesting {
    CheckoutTesting {
        testing: load_testing(checkout),
        draft: read(checkout, TESTING_DRAFT_FILE),
    }
}

/// Where a task's file comes from: its own checkout when it has one, else
/// the project's folder (saved there and not committed yet), as the rules.
pub fn testing_source<'a>(checkout: &'a str, project_root: &'a str) -> &'a str {
    if path(checkout, TESTING_FILE).is_file() || project_root.trim().is_empty() {
        checkout
    } else {
        project_root
    }
}

/// The commit a checkout is on, short; empty without one.
pub fn checkout_commit(checkout: &str) -> String {
    crate::git_command::run_git_output(checkout, &["rev-parse", "--short", "HEAD"])
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .unwrap_or_default()
}

/// What a deploy of this checkout is looked for by.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckoutHead {
    /// The whole commit; empty without one.
    pub sha: String,
    /// A remote branch this computer knows holds it.
    pub pushed: bool,
    /// What changed since, new files too (a new folder counts once). How the
    /// project is tested is not what is under test.
    pub changed: usize,
}

pub fn checkout_head(checkout: &str) -> CheckoutHead {
    let read = |args: &[&str]| {
        crate::git_command::run_git_output(checkout, args)
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
            .unwrap_or_default()
    };
    let sha = read(&["rev-parse", "HEAD"]);
    if sha.is_empty() {
        return CheckoutHead::default();
    }
    let holds = read(&["for-each-ref", "--count=1", "--contains", &sha, "refs/remotes"]);
    let changed = read(&[
        "status",
        "--porcelain",
        "--untracked-files=normal",
        "--",
        &format!(":(exclude){TESTING_FILE}"),
        &format!(":(exclude){TESTING_DRAFT_FILE}"),
    ]);
    CheckoutHead {
        pushed: !holds.is_empty(),
        changed: changed.lines().count(),
        sha,
    }
}

fn remove(checkout: &str, file: &str) -> Result<(), String> {
    match fs::remove_file(path(checkout, file)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{file}: {error}"))
        }
        _ => Ok(()),
    }
}

fn save(checkout: &str, testing: &ProjectTesting) -> Result<(), String> {
    if testing.is_empty() {
        return remove(checkout, TESTING_FILE);
    }
    let path = path(checkout, TESTING_FILE);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    }
    fs::write(&path, project_testing::render(testing))
        .map_err(|error| format!("{TESTING_FILE}: {error}"))
}

/// Makes `change` on the file as it is now.
pub fn change_testing(checkout: &str, change: TestingChange) -> Result<(), String> {
    match change {
        TestingChange::DiscardDraft => remove(checkout, TESTING_DRAFT_FILE),
        TestingChange::AcceptDraft => {
            let draft = read(checkout, TESTING_DRAFT_FILE)
                .ok_or_else(|| "the draft is no longer there".to_string())?;
            save(checkout, &draft)?;
            remove(checkout, TESTING_DRAFT_FILE)
        }
        change => {
            // A file we could not read is not overwritten with an empty one.
            let known = path(checkout, TESTING_FILE);
            if known.exists() && fs::read_to_string(&known).is_err() {
                return Err(format!("{TESTING_FILE} could not be read"));
            }
            let mut testing = load_testing(checkout);
            testing.apply(change)?;
            save(checkout, &testing)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::project_testing::TestFlow;

    fn flow(name: &str) -> TestingChange {
        TestingChange::SaveFlow {
            previous: String::new(),
            flow: TestFlow {
                name: name.into(),
                steps: vec!["Abrir.".into()],
                ..Default::default()
            },
        }
    }

    #[test]
    fn items_are_saved_one_at_a_time_and_an_empty_file_leaves() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        assert!(load_testing(root).is_empty());
        change_testing(root, flow("Entrar")).unwrap();
        change_testing(root, flow("Comprar")).unwrap();
        assert!(change_testing(root, flow("Entrar")).is_err());
        assert_eq!(load_testing(root).flows.len(), 2);
        for name in ["Entrar", "Comprar"] {
            change_testing(root, TestingChange::DeleteFlow { name: name.into() }).unwrap();
        }
        assert!(!path(root, TESTING_FILE).exists());
    }

    #[test]
    fn a_draft_only_becomes_the_file_when_the_person_accepts_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        change_testing(root, flow("Entrar")).unwrap();
        let draft = "## Flow: Comprar\n\n1. Abrir a loja.\n";
        fs::write(path(root, TESTING_DRAFT_FILE), draft).unwrap();
        let read = read_testing(root);
        assert_eq!(read.testing.flows[0].name, "Entrar");
        assert_eq!(read.draft.unwrap().flows[0].name, "Comprar");
        change_testing(root, TestingChange::AcceptDraft).unwrap();
        let read = read_testing(root);
        assert_eq!(read.testing.flows[0].name, "Comprar");
        assert_eq!(read.draft, None);
        assert!(change_testing(root, TestingChange::AcceptDraft).is_err());
        change_testing(root, TestingChange::DiscardDraft).unwrap();
        assert_eq!(load_testing(root).flows.len(), 1);
    }

    #[test]
    fn a_worktree_without_the_file_uses_the_projects() {
        let (project, task) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (project, task) = (
            project.path().to_str().unwrap(),
            task.path().to_str().unwrap(),
        );
        change_testing(project, flow("Entrar")).unwrap();
        assert_eq!(testing_source(task, project), project);
        change_testing(task, flow("Comprar")).unwrap();
        assert_eq!(testing_source(task, project), task);
        assert_eq!(testing_source(task, ""), task);
    }

    #[test]
    fn a_commit_counts_as_pushed_only_when_a_remote_branch_holds_it() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_string_lossy().to_string();
        let git = |args: &[&str]| {
            let mut all = vec!["-c", "user.name=t", "-c", "user.email=t@t.test"];
            all.extend(args);
            assert!(crate::git_command::run_git_output(&folder, &all).unwrap().status.success());
        };
        git(&["init", "-q"]);
        assert_eq!(checkout_head(&folder), CheckoutHead::default(), "no commit yet");
        std::fs::write(dir.path().join("a"), "1").unwrap();
        git(&["add", "a"]);
        git(&["commit", "-qm", "one"]);
        let head = checkout_head(&folder);
        assert_eq!((head.sha.len(), head.pushed, head.changed), (40, false, 0));
        git(&["update-ref", "refs/remotes/origin/work", "HEAD"]);
        std::fs::write(dir.path().join("a"), "2").unwrap();
        std::fs::write(dir.path().join("new"), "x").unwrap();
        change_testing(&folder, flow("Comprar")).unwrap();
        let head = checkout_head(&folder);
        assert_eq!((head.pushed, head.changed), (true, 2), "the edit and the new file");
    }
}
