//! Merging a delegation worktree into a checkout that moved on: a sibling's
//! edits already landed there, or the parent kept working. Each file the
//! child changed is merged on its own, three-way against the commit the
//! worktree was cut from. The result is frozen like a strict apply, so the
//! same install, rollback and recovery run after it; one file that cannot be
//! merged stops the whole apply before anything is written.

use super::*;

/// How the error of a merge that found conflicts starts.
pub const MERGE_CONFLICT_PREFIX: &str = "both sides changed the same lines of: ";
/// The error of an apply with nothing to bring over.
pub const NOTHING_TO_APPLY: &str = "delegation worktree has no changes to apply";

/// [`prepare_apply_artifacts`] onto a checkout that may have edits and
/// commits of its own. `base_commit` is what the worktree was cut from.
pub fn prepare_merge_artifacts(
    transaction_id: &str,
    destination_root: &Path,
    source_root: &Path,
    artifact_root: &Path,
    base_commit: &str,
) -> Result<PreparedApply, String> {
    prepare(
        transaction_id,
        destination_root,
        source_root,
        artifact_root,
        Some(base_commit),
    )
}

type Captured = (Snapshot, Option<Vec<u8>>);

/// What `path` becomes in the destination, `None` when the two sides cannot
/// be put together.
pub(super) fn merged_post(
    destination_root: &Path,
    source_root: &Path,
    scratch: &Path,
    base_commit: &str,
    path: &str,
    destination: &Captured,
    source: Captured,
) -> Result<Option<Captured>, String> {
    if destination.0 == source.0 || unchanged_since(destination_root, base_commit, path)? {
        return Ok(Some(source));
    }
    let (Some(ours), Some(theirs)) = (&destination.1, &source.1) else {
        // Deleted on one side, edited on the other.
        return Ok(None);
    };
    let Some(base) = base_content(source_root, base_commit, path)? else {
        // Both sides created it, differently.
        return Ok(None);
    };
    if [ours, theirs, &base].iter().any(|bytes| bytes.contains(&0)) {
        return Ok(None);
    }
    let Some(bytes) = merge_text(scratch, ours, &base, theirs)? else {
        return Ok(None);
    };
    // The child's executable bit wins only when the child changed it.
    let mode = if executable(source.0.file_mode) == base_executable(source_root, base_commit, path)?
    {
        destination.0.file_mode
    } else {
        source.0.file_mode
    };
    Ok(Some((regular_snapshot(&bytes, mode), Some(bytes))))
}

fn executable(mode: u32) -> bool {
    mode & 0o100 != 0
}

fn run(root: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    let root = root
        .to_str()
        .ok_or_else(|| "Git root path must be UTF-8".to_string())?;
    run_git_output_with_timeout(root, args.iter().copied(), GIT_LOCAL_TIMEOUT)
        .map_err(|error| format!("failed to run git {}: {error}", args[0]))
}

/// Whether the checkout still has `path` as `base_commit` does. Git compares,
/// so line-ending and other filters do not read as edits.
fn unchanged_since(root: &Path, base_commit: &str, path: &str) -> Result<bool, String> {
    let literal = format!(":(literal){path}");
    let output = run(
        root,
        &[
            "diff",
            "--quiet",
            "--no-ext-diff",
            base_commit,
            "--",
            &literal,
        ],
    )?;
    match output.status.code() {
        // An untracked file is invisible to the diff.
        Some(0) => {
            let known = !git_output(root, &["ls-tree", "-z", base_commit, "--", path])?.is_empty();
            Ok(known || current_snapshot(root, path)?.kind == SnapshotKind::Missing)
        }
        Some(1) => Ok(false),
        _ => Err(format!(
            "failed to compare {path}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )),
    }
}

fn base_entry(root: &Path, base_commit: &str, path: &str) -> Result<Vec<u8>, String> {
    git_output(root, &["ls-tree", "-z", base_commit, "--", path])
}

fn base_executable(root: &Path, base_commit: &str, path: &str) -> Result<bool, String> {
    Ok(base_entry(root, base_commit, path)?.starts_with(b"100755"))
}

/// `path` at `base_commit` as a checkout would write it.
fn base_content(root: &Path, base_commit: &str, path: &str) -> Result<Option<Vec<u8>>, String> {
    if base_entry(root, base_commit, path)?.is_empty() {
        return Ok(None);
    }
    let object = format!("{base_commit}:{path}");
    git_output(root, &["cat-file", "--filters", &object]).map(Some)
}

/// `git merge-file`: the merged text, `None` on overlapping edits.
fn merge_text(
    scratch: &Path,
    ours: &[u8],
    base: &[u8],
    theirs: &[u8],
) -> Result<Option<Vec<u8>>, String> {
    let names = ["merge-ours", "merge-base", "merge-theirs"];
    for (name, bytes) in names.iter().zip([ours, base, theirs]) {
        write_atomic_private(&scratch.join(name), bytes)?;
    }
    let output = run(
        scratch,
        &["merge-file", "-p", "--quiet", names[0], names[1], names[2]],
    );
    for name in names {
        let _ = fs::remove_file(scratch.join(name));
    }
    let output = output?;
    match output.status.code() {
        Some(0) => Ok(Some(output.stdout)),
        // The count of conflicts, capped at 127; above it git failed.
        Some(1..=127) => Ok(None),
        _ => Err(format!(
            "git merge-file failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{git, id, repo};
    use super::*;

    fn head(root: &Path) -> String {
        git_stdout(root, &["rev-parse", "HEAD"]).expect("head")
    }

    /// Prepares and installs, as the command layer does.
    fn merge(source: &Path, destination: &Path, artifacts: &Path) -> Result<Vec<String>, String> {
        let transaction = id();
        let prepared =
            prepare_merge_artifacts(&transaction, destination, source, artifacts, &head(source))?;
        apply_prepared_artifacts(
            &transaction,
            destination,
            source,
            artifacts,
            &prepared.manifest_digest,
        )
        .map(|output| output.changed_files)
    }

    fn numbered(edits: &[(usize, &str)]) -> String {
        (1..=20)
            .map(|line| {
                edits
                    .iter()
                    .find(|(at, _)| *at == line)
                    .map_or_else(|| format!("line {line}\n"), |(_, text)| format!("{text}\n"))
            })
            .collect()
    }

    /// `repo()` with a 20-line `tracked.txt` as the common base.
    fn long_repo() -> (
        tempfile::TempDir,
        tempfile::TempDir,
        PathBuf,
        PathBuf,
        PathBuf,
    ) {
        let (keep, other, source, destination, artifacts) = repo();
        fs::write(source.join("tracked.txt"), numbered(&[])).expect("base");
        git(&source, &["commit", "-qam", "long base"]);
        git(
            &destination,
            &["checkout", "-q", "--detach", &head(&source)],
        );
        (keep, other, source, destination, artifacts)
    }

    #[test]
    fn a_child_lands_beside_a_siblings_uncommitted_edits() {
        let (_keep, _other, source, destination, artifacts) = long_repo();
        fs::write(destination.join("tracked.txt"), numbered(&[(2, "sibling")])).expect("sibling");
        fs::write(destination.join("sibling.txt"), "new\n").expect("sibling file");
        fs::write(source.join("tracked.txt"), numbered(&[(18, "child")])).expect("child");
        fs::write(source.join("child.txt"), "new\n").expect("child file");

        let changed = merge(&source, &destination, &artifacts).expect("merge");

        assert_eq!(changed, ["child.txt", "tracked.txt"]);
        assert_eq!(
            fs::read_to_string(destination.join("tracked.txt")).expect("merged"),
            numbered(&[(2, "sibling"), (18, "child")])
        );
        assert!(destination.join("sibling.txt").exists());
    }

    #[test]
    fn a_child_lands_after_the_parent_committed() {
        let (_keep, _other, source, destination, artifacts) = long_repo();
        fs::write(destination.join("tracked.txt"), numbered(&[(2, "parent")])).expect("parent");
        git(&destination, &["commit", "-qam", "parent moved on"]);
        fs::write(source.join("tracked.txt"), numbered(&[(18, "child")])).expect("child");

        // The base is the child's commit, not the parent's new one.
        merge(&source, &destination, &artifacts).expect("merge");

        assert_eq!(
            fs::read_to_string(destination.join("tracked.txt")).expect("merged"),
            numbered(&[(2, "parent"), (18, "child")])
        );
    }

    #[test]
    fn a_conflict_names_the_files_and_writes_nothing() {
        let (_keep, _other, source, destination, artifacts) = long_repo();
        fs::write(destination.join("tracked.txt"), numbered(&[(5, "parent")])).expect("parent");
        fs::write(destination.join("both.txt"), "parent\n").expect("parent file");
        fs::write(source.join("tracked.txt"), numbered(&[(5, "child")])).expect("child");
        fs::write(source.join("both.txt"), "child\n").expect("child file");
        fs::write(source.join("only-child.txt"), "x\n").expect("child file");

        let error = merge(&source, &destination, &artifacts).expect_err("conflict");

        assert_eq!(
            error,
            format!("{MERGE_CONFLICT_PREFIX}both.txt, tracked.txt")
        );
        assert_eq!(
            fs::read_to_string(destination.join("tracked.txt")).expect("kept"),
            numbered(&[(5, "parent")])
        );
        assert!(!destination.join("only-child.txt").exists());
    }

    #[test]
    fn an_edit_against_a_deletion_is_a_conflict() {
        let (_keep, _other, source, destination, artifacts) = long_repo();
        fs::remove_file(destination.join("tracked.txt")).expect("parent deletes");
        fs::write(source.join("tracked.txt"), numbered(&[(5, "child")])).expect("child");
        assert!(merge(&source, &destination, &artifacts)
            .expect_err("conflict")
            .starts_with(MERGE_CONFLICT_PREFIX));
        assert!(!destination.join("tracked.txt").exists());
    }

    #[test]
    fn a_child_that_changed_nothing_says_so() {
        let (_keep, _other, source, destination, artifacts) = long_repo();
        assert_eq!(
            merge(&source, &destination, &artifacts).expect_err("nothing"),
            NOTHING_TO_APPLY
        );
    }
}
