//! The folder a pull request's review reads: `code/`, the repository at the
//! pull request's commit, and `patches/`, every changed file's patch. It is
//! made for one run and removed with it. The person's checkout is never
//! touched: the commits are fetched into their clone, and the folder is a
//! clone of its own sharing those objects.
//!
//! The code is someone else's and not yet reviewed, so nothing of it runs or
//! configures anything here: no repository hook, no LFS filter, links
//! written as plain files, and the agent starts above `code/`, where the
//! `.claude`, `.codex` or `.mcp.json` a pull request brings is only text.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use dcc_core::domain::pr_review::checkout::{PullRequestToRead, CODE_DIR, PATCHES_DIR};
use dcc_infra::git::run_git_output_with_timeout;
use dcc_infra::workspace_deletion::delegation::validate_branch_for_fetch;

use super::workspace_support::{
    resolve_default_remote_name, run_git_network_output_with_workspace_auth,
};

/// Writing out a large repository.
const CHECKOUT_TIMEOUT: Duration = Duration::from_secs(180);
/// A folder a crash left behind goes after this long; no run lasts it.
const ABANDONED: Duration = Duration::from_secs(24 * 60 * 60);

/// The folder of one review; dropping it removes it.
#[derive(Debug)]
pub struct ReviewFolder {
    path: PathBuf,
    head: String,
    change: String,
    patches: Vec<(String, String)>,
}

impl ReviewFolder {
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The commit under review.
    pub fn head(&self) -> &str {
        &self.head
    }

    /// The same for as long as the pull request changes the same lines,
    /// wherever a merge of the base moved them.
    pub fn change(&self) -> &str {
        &self.change
    }

    /// Every changed file with something to read, and its patch.
    pub fn patches(&self) -> &[(String, String)] {
        &self.patches
    }

    /// What changed from `commit` to the one under review, the base's
    /// changes that came in between too; `None` when that commit is gone.
    pub fn since(&self, commit: &str) -> Option<Vec<(String, String)>> {
        if commit.len() < 40 || !commit.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let code = self.path.join(CODE_DIR).to_string_lossy().to_string();
        let text = diff(&code, commit, &self.head).ok()?;
        // A file only renamed or binary counts too, by its header.
        Some(
            split_patches(&text)
                .into_iter()
                .filter_map(|patch| Some((changed_path(patch)?, patch.to_string())))
                .collect(),
        )
    }
}

impl Drop for ReviewFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Where the folders are made: `~/.dcc/pr-reviews`. A development build, and
/// with it every test, uses the temp folder.
fn folders() -> Option<PathBuf> {
    if cfg!(debug_assertions) {
        return Some(std::env::temp_dir().join("dcc-pr-reviews-dev"));
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    Some(PathBuf::from(home).join(".dcc").join("pr-reviews"))
}

/// Makes the folder for `pull` out of the clone at `root`.
pub fn prepare(
    db_path: &Path,
    root: &str,
    pull: &PullRequestToRead,
) -> Result<ReviewFolder, String> {
    let folders = folders().ok_or("no home folder")?;
    prepare_in(&folders, root, pull, |args| {
        run_git_network_output_with_workspace_auth(db_path, root, args, pull.forge_login.as_deref())
    })
}

fn prepare_in(
    folders: &Path,
    root: &str,
    pull: &PullRequestToRead,
    network: impl Fn(&[&str]) -> Result<std::process::Output, String>,
) -> Result<ReviewFolder, String> {
    validate_branch_for_fetch(root, &pull.base_branch)?;
    drop_abandoned(folders);
    let id = uuid::Uuid::new_v4().simple().to_string();
    let mut folder = ReviewFolder {
        path: folders.join(&id),
        head: String::new(),
        change: String::new(),
        patches: Vec::new(),
    };
    std::fs::create_dir_all(&folder.path).map_err(|error| error.to_string())?;

    let head_ref = format!("refs/dcc/pr-review/{id}/head");
    let base_ref = format!("refs/dcc/pr-review/{id}/base");
    let made: Result<(), String> = (|| {
        let remote = resolve_default_remote_name(root)?;
        let head_spec = format!("+{}:{head_ref}", pull.head_ref());
        let base_spec = format!("+refs/heads/{}:{base_ref}", pull.base_branch);
        checked(
            network(&[
                "fetch",
                "--quiet",
                "--no-tags",
                // Only the two refs below: not the person's `origin/*`.
                "--refmap=",
                &remote,
                &head_spec,
                &base_spec,
            ])?,
            "git fetch",
        )?;
        let newest = git(root, &["rev-parse", "--verify", &head_ref])?;
        let base = git(root, &["rev-parse", "--verify", &base_ref])?;
        // The commit whose patches the comments go on, unless it was
        // rewritten away since.
        let head = pull
            .head_sha
            .as_deref()
            .filter(|sha| sha.len() >= 40 && sha.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .and_then(|sha| {
                git(
                    root,
                    &[
                        "rev-parse",
                        "--verify",
                        "--quiet",
                        &format!("{sha}^{{commit}}"),
                    ],
                )
                .ok()
            })
            .unwrap_or(newest);
        write_code(root, &folder.path, &head)?;
        (folder.change, folder.patches) = write_patches(&folder.path, &base, &head)?;
        folder.head = head;
        Ok(())
    })();
    for name in [&head_ref, &base_ref] {
        let _ = git(root, &["update-ref", "-d", name]);
    }
    made.map(|()| folder)
}

fn write_code(root: &str, folder: &Path, head: &str) -> Result<(), String> {
    let code = folder.join(CODE_DIR).to_string_lossy().to_string();
    git(
        root,
        &[
            "clone",
            "--quiet",
            "--shared",
            "--no-checkout",
            "--config",
            "core.symlinks=false",
            root,
            &code,
        ],
    )?;
    git(
        &code,
        &[
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "filter.lfs.smudge=",
            "-c",
            "filter.lfs.process=",
            "-c",
            "filter.lfs.required=false",
            "checkout",
            "--quiet",
            "--detach",
            head,
        ],
    )
    .map(|_| ())
}

/// One file per changed path, as the forge shows the pull request: from
/// where it left the base. Comes back with the change's own mark.
fn write_patches(
    folder: &Path,
    base: &str,
    head: &str,
) -> Result<(String, Vec<(String, String)>), String> {
    let code = folder.join(CODE_DIR).to_string_lossy().to_string();
    let from = git(&code, &["merge-base", base, head])?;
    let diff = diff(&code, &from, head)?;
    let patches = folder.join(PATCHES_DIR);
    std::fs::create_dir_all(&patches).map_err(|error| error.to_string())?;
    let mut written = Vec::new();
    for patch in split_patches(&diff) {
        let Some(path) = patch_path(patch) else {
            continue;
        };
        let file = patches.join(format!("{path}.patch"));
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        std::fs::write(file, patch).map_err(|error| error.to_string())?;
        written.push((path.to_string(), patch.to_string()));
    }
    Ok((change_mark(&diff), written))
}

fn diff(code: &str, from: &str, to: &str) -> Result<String, String> {
    git(
        code,
        &[
            "-c",
            "core.quotePath=false",
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--find-renames",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            from,
            to,
        ],
    )
}

/// A diff without what a merge of the base moves: where each hunk is and
/// the blobs' names. A binary's names are all there is of it, so they stay.
fn change_mark(diff: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for patch in split_patches(diff) {
        let binary = patch.contains("\nBinary files ");
        for line in patch.lines() {
            if line.starts_with("@@") {
                "@@".hash(&mut hasher);
            } else if binary || !(line.starts_with("index ") || line.starts_with("similarity ")) {
                line.hash(&mut hasher);
            }
        }
    }
    format!("{:016x}", hasher.finish())
}

/// Each file's part of a diff. A content line starts with ` `, `+`, `-` or
/// `\`, so only a header starts with `diff --git`.
fn split_patches(diff: &str) -> Vec<&str> {
    let mut starts: Vec<usize> = diff
        .match_indices("\ndiff --git ")
        .map(|(at, _)| at + 1)
        .collect();
    if diff.starts_with("diff --git ") {
        starts.insert(0, 0);
    }
    let ends = starts.iter().skip(1).copied().chain([diff.len()]);
    starts
        .iter()
        .zip(ends)
        .map(|(start, end)| &diff[*start..end])
        .collect()
}

/// The path a patch is about: the new one, or the old one of a deleted file.
/// None without content (a pure rename, a binary), which has nothing to read.
fn patch_path(patch: &str) -> Option<&str> {
    let header = patch.lines().take_while(|line| !line.starts_with("@@"));
    let mut old = None;
    for line in header {
        // Git ends a name that has a space with a tab.
        if let Some(path) = line.strip_prefix("+++ b/") {
            return Some(path.trim_end_matches('\t'));
        }
        if let Some(path) = line.strip_prefix("--- a/") {
            old = Some(path.trim_end_matches('\t'));
        }
    }
    old
}

/// The path any changed file is about, one without content too.
fn changed_path(patch: &str) -> Option<String> {
    if let Some(path) = patch_path(patch) {
        return Some(path.to_string());
    }
    let header = patch.lines().take_while(|line| !line.starts_with("@@"));
    for line in header {
        if let Some(path) = line.strip_prefix("rename to ") {
            return Some(path.to_string());
        }
    }
    // `diff --git a/x b/x`: both halves are the same name.
    let names = patch.lines().next()?.strip_prefix("diff --git a/")?;
    let half = names.len().checked_sub(3)? / 2;
    names.get(..half).map(str::to_string)
}

fn drop_abandoned(folders: &Path) {
    let Ok(entries) = std::fs::read_dir(folders) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|at| SystemTime::now().duration_since(at).ok())
            .is_some_and(|age| age > ABANDONED);
        if old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

fn git(root: &str, args: &[&str]) -> Result<String, String> {
    let what = args
        .iter()
        .find(|arg| !arg.starts_with('-') && !arg.contains('='))
        .copied()
        .unwrap_or("git");
    let args: Vec<OsString> = args.iter().map(OsString::from).collect();
    let output = run_git_output_with_timeout(root, args, CHECKOUT_TIMEOUT)?;
    checked(output, what).map(|text| text.trim_end().to_string())
}

fn checked(output: std::process::Output, what: &str) -> Result<String, String> {
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).to_string());
    }
    let said = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(format!("{what}: {said}"))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in super::super) fn run(dir: &Path, args: &[&str]) -> String {
        let output = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    pub(in super::super) fn write(dir: &Path, path: &str, text: &str) {
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    /// A forge with a pull request, and the person's clone, on `main` with
    /// an edit of their own.
    pub(in super::super) fn forge(dir: &Path) -> (PathBuf, String) {
        let origin = dir.join("origin");
        std::fs::create_dir_all(&origin).unwrap();
        run(&origin, &["init", "-q", "-b", "main"]);
        write(&origin, "src/pay.rs", "fn pay() {}\n");
        write(&origin, "src/caller.rs", "fn call() { pay() }\n");
        write(&origin, "old name.txt", "gone\n");
        run(&origin, &["add", "."]);
        run(&origin, &["commit", "-q", "-m", "one"]);
        run(dir, &["clone", "-q", &origin.to_string_lossy(), "mine"]);
        run(&origin, &["checkout", "-q", "-b", "feature"]);
        write(&origin, "src/pay.rs", "fn pay() { todo!() }\n");
        write(&origin, "src/ação nova.rs", "diff --git a/x b/x\n");
        write(&origin, ".claude/settings.json", "{}\n");
        std::fs::remove_file(origin.join("old name.txt")).unwrap();
        run(&origin, &["add", "-A"]);
        run(&origin, &["commit", "-q", "-m", "two"]);
        let head = run(&origin, &["rev-parse", "HEAD"]);
        run(&origin, &["update-ref", "refs/pull/7/head", &head]);
        // The base moved on: that is not part of the pull request.
        run(&origin, &["checkout", "-q", "main"]);
        write(&origin, "src/other.rs", "later\n");
        run(&origin, &["add", "."]);
        run(&origin, &["commit", "-q", "-m", "three"]);
        let mine = dir.join("mine");
        write(&mine, "src/pay.rs", "my edit\n");
        (mine, head)
    }

    pub(in super::super) fn pull(head_sha: Option<String>) -> PullRequestToRead {
        PullRequestToRead {
            provider: "github".into(),
            number: 7,
            base_branch: "main".into(),
            head_sha,
            ..Default::default()
        }
    }

    pub(in super::super) fn prepared(
        dir: &Path,
        root: &Path,
        pull: &PullRequestToRead,
    ) -> Result<ReviewFolder, String> {
        let root = root.to_string_lossy().to_string();
        prepare_in(&dir.join("reviews"), &root, pull, |args| {
            dcc_infra::git::run_git_output(&root, args)
        })
    }

    #[test]
    fn the_folder_has_the_code_and_every_patch_and_goes_away() {
        let dir = tempfile::tempdir().unwrap();
        let (mine, head) = forge(dir.path());
        // A hook of the person's never runs for it.
        write(&mine, ".git/hooks/post-checkout", "#!/bin/sh\ntouch ran\n");
        let before = run(&mine, &["status", "--porcelain=v1", "-b"]);
        let folder = prepared(dir.path(), &mine, &pull(Some(head))).unwrap();
        let read = |path: &str| std::fs::read_to_string(folder.path().join(path));

        assert_eq!(read("code/src/pay.rs").unwrap(), "fn pay() { todo!() }\n");
        assert!(read("code/src/caller.rs").is_ok());
        assert!(read("patches/src/pay.rs.patch")
            .unwrap()
            .contains("+fn pay() { todo!() }"));
        assert!(read("patches/src/ação nova.rs.patch")
            .unwrap()
            .contains("+diff --git a/x b/x"));
        assert!(read("patches/old name.txt.patch")
            .unwrap()
            .contains("-gone"));
        assert!(read("patches/src/other.rs.patch").is_err());
        // What a pull request brings for an agent stays under the code.
        assert!(!folder.path().join(".claude").exists());
        assert!(!folder.path().join("code/ran").exists());

        // The person's clone is as it was.
        assert_eq!(run(&mine, &["status", "--porcelain=v1", "-b"]), before);
        assert_eq!(run(&mine, &["for-each-ref", "refs/dcc"]), "");
        let path = folder.path().to_path_buf();
        drop(folder);
        assert!(!path.exists());
    }

    /// A merge of the base leaves the change as it was, and what it brought
    /// is told apart; a new commit of the author does not.
    #[test]
    fn a_merge_of_the_base_is_not_a_new_change() {
        let dir = tempfile::tempdir().unwrap();
        let (mine, first) = forge(dir.path());
        let origin = dir.path().join("origin");
        let push = |message: &str| {
            let head = run(&origin, &["rev-parse", "HEAD"]);
            run(&origin, &["update-ref", "refs/pull/7/head", &head]);
            assert!(!message.is_empty());
            head
        };
        let before = prepared(dir.path(), &mine, &pull(None)).unwrap();
        assert_eq!(before.head(), first);
        run(&origin, &["checkout", "-q", "feature"]);
        run(&origin, &["merge", "-q", "--no-edit", "main"]);
        push("merge");
        let merged = prepared(dir.path(), &mine, &pull(None)).unwrap();
        assert_eq!(merged.change(), before.change());
        let paths = |moved: Vec<(String, String)>| -> Vec<String> {
            moved.into_iter().map(|(path, _)| path).collect()
        };
        assert_eq!(paths(merged.since(&first).unwrap()), ["src/other.rs"]);
        assert!(merged.since(&"0".repeat(40)).is_none());
        assert!(merged.since("HEAD").is_none());

        write(&origin, "src/pay.rs", "fn pay() { done() }\n");
        run(&origin, &["commit", "-q", "-am", "four"]);
        push("fix");
        let fixed = prepared(dir.path(), &mine, &pull(None)).unwrap();
        assert_ne!(fixed.change(), before.change());
        assert_eq!(paths(fixed.since(merged.head()).unwrap()), ["src/pay.rs"]);
        assert_eq!(
            changed_path("diff --git a/x y.png b/x y.png\nBinary files differ").as_deref(),
            Some("x y.png")
        );
    }

    /// The clone the project is at may be a task's worktree, and the commit
    /// the patches were read at may be gone by now.
    #[test]
    fn a_worktree_and_a_rewritten_commit_still_read_the_pull_request() {
        let dir = tempfile::tempdir().unwrap();
        let (mine, _) = forge(dir.path());
        run(&mine, &["worktree", "add", "-q", "--detach", "../task"]);
        let gone = "0123456789012345678901234567890123456789".to_string();
        let folder = prepared(dir.path(), &dir.path().join("task"), &pull(Some(gone))).unwrap();
        assert!(folder.path().join("patches/src/pay.rs.patch").exists());
    }

    #[test]
    fn a_pull_request_that_cannot_be_read_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let (mine, _) = forge(dir.path());
        let missing = PullRequestToRead {
            number: 8,
            ..pull(None)
        };
        assert!(prepared(dir.path(), &mine, &missing).is_err());
        let left = std::fs::read_dir(dir.path().join("reviews")).unwrap();
        assert_eq!(left.count(), 0);
        assert_eq!(run(&mine, &["for-each-ref", "refs/dcc"]), "");
        let option = PullRequestToRead {
            base_branch: "--upload-pack=x".into(),
            ..pull(None)
        };
        assert!(prepared(dir.path(), &mine, &option).is_err());
    }
}
