//! Project notes (Synara's "project notes" for its mates): in every agent
//! turn, what the team is doing in the project now and what ended in the
//! last week — who, which task, its branch — so two agents do not do the
//! same work twice nor redo what just finished. Built from DCC's own
//! records, with no model: the tasks agents work in, their state and when
//! their last turn ended.

use chrono::{DateTime, Duration, Utc};

/// The most lines a project gets, newest first.
pub const MAX_LINES_PER_PROJECT: usize = 12;
/// How far back an ended task is still told.
pub const ENDED_WINDOW_DAYS: i64 = 7;

/// Where a task stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteState {
    /// A turn runs in it now.
    Working,
    /// Open, between turns: waits for the person or the next part.
    Open,
    /// Marked done (its work was delivered).
    Done,
    /// Put away without being done.
    Archived,
}

/// A task as the notes tell it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteTask {
    pub project: String,
    pub task: String,
    pub agent: String,
    pub state: NoteState,
    /// Empty when unknown.
    pub branch: String,
    /// Its last turn's end, or its last change.
    pub at: String,
}

fn parse(at: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(at)
        .ok()
        .map(|at| at.with_timezone(&Utc))
}

/// The block for an agent's turn; none when nothing is going on.
pub fn project_notes_block(mut tasks: Vec<NoteTask>, now: DateTime<Utc>) -> Option<String> {
    let since = now - Duration::days(ENDED_WINDOW_DAYS);
    tasks.retain(|task| match task.state {
        NoteState::Working | NoteState::Open => true,
        NoteState::Done | NoteState::Archived => parse(&task.at).is_some_and(|at| at >= since),
    });
    if tasks.is_empty() {
        return None;
    }
    // Newest first, each project in the order of its newest task.
    tasks.sort_by(|a, b| b.at.cmp(&a.at));
    let mut projects: Vec<&str> = Vec::new();
    for task in &tasks {
        if !projects.contains(&task.project.as_str()) {
            projects.push(&task.project);
        }
    }
    let mut text = String::from(
        "Project notes (from DCC's records, as of this turn): what the team is doing now and what ended in the last 7 days. Before starting work, check it is not here already; build on what is open instead of redoing it.",
    );
    for project in projects {
        text.push_str(&format!("\n\n{project}:"));
        for task in tasks
            .iter()
            .filter(|task| task.project == project)
            .take(MAX_LINES_PER_PROJECT)
        {
            let state = match task.state {
                NoteState::Working => "working now",
                NoteState::Open => "open, between turns",
                NoteState::Done => "done",
                NoteState::Archived => "set aside",
            };
            let branch = if task.branch.is_empty() {
                String::new()
            } else {
                format!(", branch {}", task.branch)
            };
            let when = parse(&task.at)
                .map(|at| format!(", {}", at.format("%Y-%m-%d %H:%M UTC")))
                .unwrap_or_default();
            text.push_str(&format!(
                "\n- {} — \"{}\" ({state}{branch}{when})",
                task.agent.trim(),
                task.task.trim()
            ));
        }
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(project: &str, name: &str, state: NoteState, at: &str) -> NoteTask {
        NoteTask {
            project: project.into(),
            task: name.into(),
            agent: "Backend Checkout".into(),
            state,
            branch: if name == "Cupom" { "cupom-api".into() } else { String::new() },
            at: at.into(),
        }
    }

    #[test]
    fn what_runs_and_what_ended_this_week_newest_first() {
        let now = DateTime::parse_from_rfc3339("2026-12-15T12:00:00Z").unwrap().with_timezone(&Utc);
        let block = project_notes_block(
            vec![
                task("Checkout", "Webhook", NoteState::Done, "2026-12-14T10:00:00Z"),
                task("Checkout", "Cupom", NoteState::Working, "2026-12-15T11:00:00Z"),
                task("Checkout", "Antigo", NoteState::Done, "2026-12-01T10:00:00Z"),
                task("Loja", "Banner", NoteState::Open, "2026-12-10T10:00:00Z"),
            ],
            now,
        )
        .unwrap();
        let cupom = block.find("\"Cupom\" (working now, branch cupom-api").unwrap();
        let webhook = block.find("\"Webhook\" (done").unwrap();
        assert!(cupom < webhook, "newest first");
        // An ended task older than a week is not told; an open one always is.
        assert!(!block.contains("Antigo"));
        assert!(block.contains("Loja:\n- Backend Checkout — \"Banner\" (open, between turns"));
        assert!(block.find("Checkout:").unwrap() < block.find("Loja:").unwrap());
        assert!(project_notes_block(Vec::new(), now).is_none());
        let many: Vec<NoteTask> = (0..20)
            .map(|index| task("Checkout", &format!("T{index}"), NoteState::Open, "2026-12-15T10:00:00Z"))
            .collect();
        let block = project_notes_block(many, now).unwrap();
        assert_eq!(block.matches("\n- ").count(), MAX_LINES_PER_PROJECT);
    }
}
