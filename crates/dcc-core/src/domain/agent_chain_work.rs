//! The work a request already has when the Coordinator passes its next
//! part (Synara's hand-off with "project and branch"). A part passed after
//! another came back depends on it, so it goes where that work is: in the
//! same project the next teammate continues the same task — one branch, one
//! pull request, the Reviewer sees the feature whole — and in another
//! project its own task gets that task's branch to work against, without
//! waiting for a merge.
//!
//! The return carries the tasks as lines DCC reads back (`work_lines`); the
//! Coordinator's pass carries them on (`agent_chain::carried_answer`); the
//! next teammate's `dcc_open_task` reads them from its turn
//! (`prior_work`) and DCC decides by rule (`continuation`), with no model.

const WORK_LINE: &str = "Work so far: task ";

/// A task the request already has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PriorWork {
    /// The task (workspace) id.
    pub task_id: String,
    pub project_id: String,
    /// The branch its worktree is on; empty when unknown.
    pub branch: String,
    /// The teammate whose work it is.
    pub by: String,
    /// The task's folder, for a task elsewhere to look at before a branch
    /// exists (DCC names it when the work is sent); empty when unknown.
    pub folder: String,
}

/// The lines a return carries, one per task, for DCC to read back.
pub fn work_lines(work: &[PriorWork]) -> String {
    work.iter()
        .map(|task| {
            format!(
                "{WORK_LINE}{} in project {} on branch {} by {} at {}\n",
                task.task_id,
                task.project_id,
                if task.branch.is_empty() { "-" } else { &task.branch },
                task.by.trim(),
                if task.folder.is_empty() { "-" } else { &task.folder },
            )
        })
        .collect()
}

/// The tasks `prompt` carries.
pub fn prior_work(prompt: &str) -> Vec<PriorWork> {
    prompt
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix(WORK_LINE)?;
            let (task_id, rest) = rest.split_once(" in project ")?;
            let (project_id, rest) = rest.split_once(" on branch ")?;
            let (branch, rest) = rest.split_once(" by ")?;
            let (by, folder) = rest.rsplit_once(" at ")?;
            let folder = folder.trim();
            Some(PriorWork {
                task_id: task_id.trim().to_string(),
                project_id: project_id.trim().to_string(),
                branch: if branch.trim() == "-" {
                    String::new()
                } else {
                    branch.trim().to_string()
                },
                by: by.trim().to_string(),
                folder: if folder == "-" { String::new() } else { folder.to_string() },
            })
        })
        .filter(|task| !task.task_id.is_empty() && !task.project_id.is_empty())
        .collect()
}

/// Where the next part goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Continuation<'a> {
    /// No work before it: a task of its own, as always.
    Fresh,
    /// The same project: the same task, in its worktree.
    SameTask(&'a PriorWork),
    /// Another project: its own task, told where the work before it is.
    Alongside(&'a PriorWork),
}

/// The rule: a task of the same project continues it (the most recent one
/// when there are several); else the first of another project goes along.
/// Only a task in its own worktree continues another: the project's
/// checkout is not a place two tasks share.
pub fn continuation<'a>(work: &'a [PriorWork], project_id: &str, worktree: bool) -> Continuation<'a> {
    if let Some(same) = work.iter().rev().find(|task| task.project_id == project_id) {
        return if worktree {
            Continuation::SameTask(same)
        } else {
            Continuation::Fresh
        };
    }
    work.first().map_or(Continuation::Fresh, Continuation::Alongside)
}

/// What a teammate continuing a task is told under its brief, in place of
/// "this worktree is new".
pub fn continue_note(prior: &PriorWork) -> String {
    format!(
        "(DCC) This task continues {}'s work on the same request: same worktree{}, and their changes are already here. Build on them and do not undo them. Do not create another worktree or branch and do not switch branches. Commit your part as its own commit.",
        prior.by.trim(),
        if prior.branch.is_empty() {
            String::new()
        } else {
            format!(" and branch ({})", prior.branch)
        }
    )
}

/// What a task in another project is told about the work before it.
pub fn alongside_note(prior: &PriorWork, project: &str) -> String {
    let place = match (prior.branch.is_empty(), prior.folder.is_empty()) {
        (false, _) => format!("on branch {}", prior.branch),
        (true, false) => format!("in the folder {} (its branch is named when it is sent)", prior.folder),
        (true, true) => "in its own task".to_string(),
    };
    format!(
        "(DCC) The part before yours is {}'s, in project {project}, {place}; its answer above has what it made (endpoints, formats). Work from that now — do not wait for it to be merged, and do not edit that folder. When you need it running, run it from there. Your pull request merges after theirs; say so when you open it.",
        prior.by.trim()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work(task: &str, project: &str, branch: &str) -> PriorWork {
        PriorWork {
            task_id: task.into(),
            project_id: project.into(),
            branch: branch.into(),
            by: "Backend Checkout".into(),
            folder: if branch.is_empty() { String::new() } else { format!("/wt/{task}") },
        }
    }

    #[test]
    fn the_lines_go_and_come_back_whole() {
        let sent = vec![work("w-1", "p-loja", "cupom-checkout"), work("w-2", "p-api", "")];
        let prompt = format!("↪ Backend → Coordenador: returned\n\n{}\nWhat you passed on…", work_lines(&sent));
        assert_eq!(prior_work(&prompt), sent);
        assert!(prior_work("corrige o botão").is_empty());
        assert!(prior_work("Work so far: task  in project  on branch - by X").is_empty());
    }

    #[test]
    fn the_same_project_continues_the_task_and_another_goes_along() {
        let work = vec![work("w-1", "p-api", "cupom-api"), work("w-2", "p-loja", "cupom-checkout")];
        assert_eq!(continuation(&work, "p-loja", true), Continuation::SameTask(&work[1]));
        assert_eq!(continuation(&work, "p-web", true), Continuation::Alongside(&work[0]));
        // The project's own checkout is never shared by two tasks.
        assert_eq!(continuation(&work, "p-loja", false), Continuation::Fresh);
        assert_eq!(continuation(&[], "p-loja", true), Continuation::Fresh);
    }

    #[test]
    fn the_notes_name_who_came_before_and_where() {
        let prior = work("w-1", "p-loja", "cupom-checkout");
        let note = continue_note(&prior);
        assert!(note.contains("Backend Checkout's work"));
        assert!(note.contains("(cupom-checkout)"));
        assert!(note.contains("do not undo them"));
        let along = alongside_note(&prior, "vendeagora-api");
        assert!(along.contains("on branch cupom-checkout"));
        assert!(along.contains("do not wait for it to be merged"));
        assert!(alongside_note(&work("w", "p", ""), "x").contains("in its own task"));
        let detached = PriorWork { branch: String::new(), ..prior };
        assert!(alongside_note(&detached, "x").contains("in the folder /wt/w-1"));
    }
}
