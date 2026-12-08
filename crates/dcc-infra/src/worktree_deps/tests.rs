use std::path::Path;

use super::*;

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A checkout with installed dependencies and a fresh worktree of it.
fn project(ignore: &str) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("repo");
    std::fs::create_dir_all(&source).unwrap();
    git(&source, &["init", "-q", "-b", "main"]);
    git(&source, &["config", "user.email", "t@t"]);
    git(&source, &["config", "user.name", "t"]);
    write(&source.join(".gitignore"), ignore);
    write(&source.join("package.json"), "{}");
    write(&source.join("yarn.lock"), "# lock\n");
    write(&source.join("packages/ui/package.json"), "{}");
    git(&source, &["add", "."]);
    git(&source, &["commit", "-q", "-m", "init"]);
    write(
        &source.join("node_modules/left-pad/index.js"),
        "module.exports = 1",
    );
    write(&source.join("node_modules/.cache/big"), "cache");
    std::os::unix::fs::symlink(
        "../left-pad/index.js",
        source.join("node_modules/.bin-left-pad"),
    )
    .unwrap();
    std::os::unix::fs::symlink("../packages/ui", source.join("node_modules/ui")).unwrap();
    write(&source.join("packages/ui/node_modules/x/index.js"), "1");
    let worktree = dir.path().join("worktrees/task");
    std::fs::create_dir_all(worktree.parent().unwrap()).unwrap();
    git(
        &source,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            worktree.to_str().unwrap(),
            "HEAD",
        ],
    );
    (dir, source, worktree)
}

#[test]
fn matching_lockfiles_plan_every_installed_folder_root_first() {
    let (_dir, source, worktree) = project("node_modules/\n");
    let Planned::Clone(plan) = plan(&source, &worktree) else {
        panic!("expected a clone plan");
    };
    assert_eq!(
        plan.folders,
        vec!["".to_string(), "packages/ui".to_string()]
    );
}

#[test]
fn a_bare_ignore_rule_works_too() {
    let (_dir, source, worktree) = project("node_modules\n");
    assert!(matches!(plan(&source, &worktree), Planned::Clone(_)));
}

#[test]
fn a_changed_lockfile_is_said_and_nothing_is_copied() {
    let (_dir, source, worktree) = project("node_modules/\n");
    write(&worktree.join("yarn.lock"), "# other lock\n");
    assert_eq!(
        plan(&source, &worktree),
        Planned::Skip(SkipReason::LockfileChanged, Some("yarn.lock".into()))
    );
}

#[test]
fn a_checkout_on_another_branch_lends_its_turn_to_a_worktree_that_matches() {
    let (dir, source, worktree) = project("node_modules/\n");
    // The checkout moved to a work branch with another lockfile.
    git(&source, &["checkout", "-q", "-b", "work"]);
    write(&source.join("yarn.lock"), "# work lock\n");
    git(&source, &["commit", "-q", "-am", "work"]);
    // Nothing else installed: the checkout's reason stands.
    assert_eq!(
        plan_any(&source, &worktree),
        Planned::Skip(SkipReason::LockfileChanged, Some("yarn.lock".into()))
    );
    // An earlier task from main, installed: the new one clones from it.
    let older = dir.path().join("worktrees/older");
    git(
        &source,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            older.to_str().unwrap(),
            "main",
        ],
    );
    write(&older.join("node_modules/left-pad/index.js"), "1");
    let Planned::Clone(plan) = plan_any(&source, &worktree) else {
        panic!("expected a clone plan from the other worktree");
    };
    assert_eq!(
        plan.source.canonicalize().unwrap(),
        older.canonicalize().unwrap()
    );
    assert_eq!(plan.folders, vec!["".to_string()]);
}

#[test]
fn nothing_when_not_ignored_or_already_there_or_without_lockfile() {
    let (_dir, source, worktree) = project("dist/\n");
    assert_eq!(plan(&source, &worktree), Planned::Nothing);

    let (_dir, source, worktree) = project("node_modules/\n");
    write(
        &worktree.join("node_modules/mine"),
        "installed by the agent",
    );
    write(&worktree.join("packages/ui/node_modules/mine"), "too");
    assert_eq!(plan(&source, &worktree), Planned::Nothing);

    let (_dir, source, worktree) = project("node_modules/\n");
    git(&source, &["rm", "-q", "yarn.lock"]);
    git(&source, &["commit", "-q", "-m", "no lock"]);
    git(&worktree, &["checkout", "-q", "--detach", "main"]);
    assert_eq!(plan(&source, &worktree), Planned::Nothing);
}

#[cfg(target_os = "macos")]
#[test]
fn the_clone_lands_without_caches_and_with_its_links() {
    let (dir, source, worktree) = project("node_modules/\n");
    let Planned::Clone(plan) = plan(&source, &worktree) else {
        panic!("expected a clone plan");
    };
    let Cloned::Ready { folders, .. } = clone(&plan, DEADLINE) else {
        panic!("expected the clone to land");
    };
    assert_eq!(folders, 2);
    assert!(worktree.join("node_modules/left-pad/index.js").is_file());
    assert!(worktree
        .join("packages/ui/node_modules/x/index.js")
        .is_file());
    assert!(!worktree.join("node_modules/.cache").exists());
    assert_eq!(
        std::fs::read_link(worktree.join("node_modules/ui")).unwrap(),
        Path::new("../packages/ui")
    );
    assert!(worktree.join("node_modules/ui/package.json").is_file());
    // The checkout keeps its cache; no staging is left behind.
    assert!(source.join("node_modules/.cache/big").is_file());
    let leftovers: Vec<_> = std::fs::read_dir(dir.path().join("worktrees"))
        .unwrap()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(STAGING_PREFIX)
        })
        .collect();
    assert!(leftovers.is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn an_absolute_link_stops_the_clone() {
    let (_dir, source, worktree) = project("node_modules/\n");
    std::os::unix::fs::symlink(&source, source.join("node_modules/escape")).unwrap();
    let Planned::Clone(plan) = plan(&source, &worktree) else {
        panic!("expected a clone plan");
    };
    assert_eq!(
        clone(&plan, DEADLINE),
        Cloned::Skip(SkipReason::UnsafeLinks)
    );
    assert!(!worktree.join("node_modules").exists());
}

#[cfg(target_os = "macos")]
#[test]
fn what_the_agent_installed_meanwhile_is_kept() {
    let (_dir, source, worktree) = project("node_modules/\n");
    let Planned::Clone(plan) = plan(&source, &worktree) else {
        panic!("expected a clone plan");
    };
    write(
        &worktree.join("node_modules/mine"),
        "installed by the agent",
    );
    write(&worktree.join("packages/ui/node_modules/mine"), "too");
    assert_eq!(clone(&plan, DEADLINE), Cloned::Nothing);
    assert!(worktree.join("node_modules/mine").is_file());
    assert!(!worktree.join("node_modules/left-pad").exists());
}

#[test]
fn links_must_stay_inside_the_worktree() {
    let root = Path::new("/w");
    let at = Path::new("/w/node_modules/.bin/tool");
    assert!(links::stays_inside(at, Path::new("../tool/cli.js"), root));
    assert!(links::stays_inside(
        Path::new("/w/node_modules/ui"),
        Path::new("../packages/ui"),
        root
    ));
    assert!(!links::stays_inside(at, Path::new("/usr/bin/node"), root));
    assert!(!links::stays_inside(at, Path::new("../../../../etc"), root));
    assert!(!links::stays_inside(at, Path::new("tool/../../x"), root));
    assert!(!links::stays_inside(at, Path::new("../.."), root));
}
