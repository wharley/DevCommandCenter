//! The Reviewer's record of each open pull request
//! (`dcc_core::domain::pr_review::record`), and the lessons it leaves in
//! the reviewing agent's own memory.

use dcc_core::domain::agent_memory::{NoteSource, MAX_NOTE_CHARS};
use dcc_core::domain::pr_review::record::ReviewRecord;

use super::*;

/// Lessons kept for each project; the oldest gives way.
const MAX_LESSONS: usize = 20;

/// How a lesson's note begins: where it comes from.
fn is_lesson(body: &str) -> bool {
    body.strip_prefix("PR #")
        .and_then(|rest| rest.split_once(": "))
        .is_some_and(|(number, _)| number.parse::<u32>().is_ok())
}

impl SessionCommandState {
    pub(crate) fn pr_review_record(
        &self,
        repository: &str,
        number: u32,
    ) -> Result<Option<ReviewRecord>> {
        self.session_repo.pr_review_record(repository, number)
    }

    pub(crate) fn keep_pr_review_record(
        &self,
        repository: &str,
        number: u32,
        record: &ReviewRecord,
    ) -> Result<()> {
        self.session_repo
            .keep_pr_review_record(repository, number, record)
    }

    /// A problem the agent let pass and the author fixed: a note of the
    /// agent for that project, which the person sees and deletes on its page.
    pub(crate) fn keep_review_lesson(
        &self,
        agent_id: &str,
        project_id: &str,
        number: u32,
        lesson: &str,
    ) -> Result<()> {
        let body: String = format!("PR #{number}: {lesson}")
            .chars()
            .take(MAX_NOTE_CHARS)
            .collect();
        let lessons: Vec<_> = self
            .session_repo
            .agent_memory(agent_id)?
            .into_iter()
            .filter(|note| {
                note.source == NoteSource::Learned
                    && note.in_layer(Some(project_id))
                    && is_lesson(&note.body)
            })
            .collect();
        // Oldest first, as the memory gives them.
        let over = (lessons.len() + 1).saturating_sub(MAX_LESSONS);
        for note in &lessons[..over] {
            self.session_repo
                .remove_agent_memory_note(agent_id, &note.id)?;
        }
        self.session_repo
            .add_agent_memory_note(agent_id, &body, NoteSource::Learned, Some(project_id))
            .map(|_| ())
    }
}

impl WorkspaceCommandState {
    /// The pull request at `root` merged or closed: its record goes.
    pub(crate) fn forget_pr_review(&self, root: &str, number: u32) {
        if let Some(repository) = crate::commands::pr_review_rounds::repository_key(root) {
            self.forget_pr_review_of(&repository, number);
        }
    }

    pub(crate) fn forget_pr_review_of(&self, repository: &str, number: u32) {
        if let Err(error) = self
            .session_state
            .session_repo
            .forget_pr_review_record(repository, number)
        {
            eprintln!("[DCC] review record of a finished pull request kept: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::agent::ReviewerPresetText;

    #[tokio::test]
    async fn lessons_have_a_ceiling_and_never_push_out_the_persons_notes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let state = SessionCommandState::new_headless(root.join("state.sqlite"), root.join("data"));
        let agent = state
            .list_resident_agents(&ReviewerPresetText::default())
            .unwrap()[0]
            .id
            .clone();
        state
            .add_agent_memory_note(&agent, "Responder em pt-BR", Some("p1"))
            .unwrap();
        for number in 1..=25 {
            state
                .keep_review_lesson(&agent, "p1", number, "Try an emptied grant")
                .unwrap();
        }
        let notes = state.agent_memory(&agent).unwrap();
        assert_eq!(notes.len(), 21);
        assert_eq!(notes[0].body, "Responder em pt-BR");
        assert!(notes[1].body.starts_with("PR #6: "));
        assert!(!is_lesson("PR #x: y") && !is_lesson("Leia o PR #3: tudo"));
    }
}
