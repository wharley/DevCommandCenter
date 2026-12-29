//! The logs of a pull request's failed checks, written in the review's
//! folder for the reviewer to read (`dcc_core::domain::pr_review::checks`).

use std::path::Path;

use dcc_core::domain::pr_review::checkout::PullRequestToRead;
use dcc_core::domain::pr_review::checks::{ReadCheck, CHECKS_DIR};
use dcc_infra::forge::context::resolve_workspace_forge_context;
use dcc_infra::forge::{failing_step, github, github_actions_job};

use crate::commands::forge_commands::ForgeCliProvider;

/// Logs read for a review, one `gh` each; a pull request with more broken
/// checks has enough to say with these.
const MAX_LOGS: usize = 4;

/// The failed checks, each with its log when it is a GitHub Actions job
/// that could be read.
pub(super) fn read(
    db_path: &Path,
    root: &str,
    pull: &PullRequestToRead,
    folder: &Path,
) -> Vec<ReadCheck> {
    let context = (!pull.checks.failed.is_empty())
        .then(|| resolve_workspace_forge_context(db_path, root, pull.forge_login.as_deref()))
        .and_then(Result::ok)
        .flatten()
        .filter(|context| context.provider == ForgeCliProvider::Github);
    write(folder, pull, |job| {
        let context = context.as_ref()?;
        github::failed_job_log(root, &context.host, job, context.effective_login.as_deref())
            .inspect_err(|error| eprintln!("[DCC] a failed check's log: {error}"))
            .ok()
    })
}

fn write(
    folder: &Path,
    pull: &PullRequestToRead,
    log_of: impl Fn(u64) -> Option<String> + Sync,
) -> Vec<ReadCheck> {
    let log_of = &log_of;
    std::thread::scope(|scope| {
        let reading: Vec<_> = pull
            .checks
            .failed
            .iter()
            .enumerate()
            .map(|(index, check)| {
                let job = check
                    .link
                    .as_deref()
                    .and_then(github_actions_job::run_and_job)
                    .filter(|_| index < MAX_LOGS)
                    .map(|(_, job)| job);
                scope.spawn(move || {
                    let step = job
                        .and_then(log_of)
                        .map(|log| failing_step::failing_step(&log))
                        .filter(|step| !step.trim().is_empty());
                    let file = format!("{CHECKS_DIR}/{}.log", index + 1);
                    let kept = step.filter(|step| {
                        std::fs::create_dir_all(folder.join(CHECKS_DIR)).is_ok()
                            && std::fs::write(folder.join(&file), step).is_ok()
                    });
                    ReadCheck {
                        name: check.name.clone(),
                        ending: kept
                            .as_deref()
                            .map(failing_step::ending)
                            .unwrap_or_default(),
                        log: kept.map(|_| file),
                    }
                })
            })
            .collect();
        reading
            .into_iter()
            .filter_map(|thread| thread.join().ok())
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::pr_review::checks::{ChecksSeen, FailedCheck};

    #[test]
    fn a_failed_job_leaves_its_log_and_another_systems_check_only_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let check = |name: &str, link: &str| FailedCheck {
            name: name.into(),
            link: Some(link.into()),
        };
        let pull = PullRequestToRead {
            checks: ChecksSeen {
                failed: vec![
                    check("Tests", "https://github.com/a/b/actions/runs/1/job/9"),
                    check("Preview", "https://vercel.com/x"),
                    check("Gone", "https://github.com/a/b/actions/runs/1/job/10"),
                ],
                ..Default::default()
            },
            ..Default::default()
        };
        let read = write(dir.path(), &pull, |job| {
            (job == 9).then(|| "##[group]Run test\nFAIL a\n##[error]exit 1".to_string())
        });
        let logs: Vec<_> = read
            .iter()
            .map(|check| (check.name.as_str(), check.log.as_deref()))
            .collect();
        assert_eq!(
            logs,
            [
                ("Tests", Some("checks/1.log")),
                ("Preview", None),
                ("Gone", None)
            ]
        );
        assert!(read[0].ending.contains("FAIL a"));
        assert!(dir.path().join("checks/1.log").is_file());
    }
}
