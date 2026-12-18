//! The branch a task has out, for the line under the composer. A task of
//! this Mac reads it from git at once. A task of a machine shows the
//! machine's last answer and asks again in the background. The read never
//! waits on the network, and a silent machine keeps the branch it last
//! said, as T3's environment cache keeps the last thing it saw.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::task_git;
use super::task_place::TaskPlace;

/// How long a machine's answer stands before it is asked again.
const EVERY: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Known {
    at: Option<Instant>,
    branch: Option<String>,
    asking: bool,
}

type Key = (String, String);

fn known() -> &'static Mutex<HashMap<Key, Known>> {
    static KNOWN: OnceLock<Mutex<HashMap<Key, Known>>> = OnceLock::new();
    KNOWN.get_or_init(Default::default)
}

pub fn current(place: &TaskPlace) -> Option<String> {
    let Some(machine) = place.machine.clone() else {
        return dcc_infra::workspace_git::resolve_current_branch_name(&place.root).ok();
    };
    let key = (machine, place.root.clone());
    let mut all = known().lock().ok()?;
    let entry = all.entry(key.clone()).or_default();
    let stale = entry.at.is_none_or(|at| at.elapsed() >= EVERY);
    if stale && !entry.asking {
        entry.asking = true;
        let place = place.clone();
        std::thread::spawn(move || {
            let branch = task_git::history_place(&place, None).branch;
            if let Ok(mut all) = known().lock() {
                let entry = all.entry(key).or_default();
                entry.asking = false;
                entry.at = Some(Instant::now());
                if branch.is_some() {
                    entry.branch = branch;
                }
            }
        });
    }
    entry.branch.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_task_never_reads_this_mac_s_git() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path().to_string_lossy().to_string();
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(&root)
                .output()
                .unwrap()
        };
        git(&["init", "-b", "here"]);
        git(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "--allow-empty",
            "-m",
            "a",
        ]);
        let local = TaskPlace::of(&root, None).unwrap();
        assert_eq!(current(&local).as_deref(), Some("here"));
        let machine = TaskPlace::of(&format!("dcc-machine://m-1{root}"), None).unwrap();
        // Nothing heard from the machine yet: no branch, never this Mac's.
        assert_eq!(current(&machine), None);
    }
}
