//! The person's side of an agent's test in a conversation: the answers to
//! its card (`/api/v1/tests/:id/answer`) and the pictures kept beside this
//! Mac's database.

use std::path::PathBuf;

use dcc_core::domain::test_run::TestRun;
use serde_json::json;

use super::desktop_api::{ApiError, DesktopApi};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestAnswer {
    Start,
    Decline,
    /// "Já entrei": what only the person could do is done.
    Done,
    Stop,
}

impl TestAnswer {
    fn wire(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Decline => "decline",
            Self::Done => "done",
            Self::Stop => "stop",
        }
    }
}

impl DesktopApi {
    pub fn answer_test(&self, id: &str, answer: TestAnswer) -> Result<(), ApiError> {
        self.post(
            &format!("/api/v1/tests/{id}/answer"),
            &json!({ "answer": answer.wire() }),
        )
        .map(|_| ())
    }
}

/// Where this test's pictures are, in the order they were taken.
pub fn shots(run: &TestRun) -> Vec<PathBuf> {
    // The id names a folder: only the ones DCC makes.
    let ours = run.id.strip_prefix("test-").is_some_and(|rest| {
        rest.len() == 32 && rest.bytes().all(|byte| byte.is_ascii_hexdigit())
    });
    if !ours {
        return Vec::new();
    }
    let folder = super::loader::database_path()
        .with_file_name("test-shots")
        .join(&run.id);
    (1..=run.shots.min(dcc_core::domain::test_run::MAX_RUN_SHOTS as u32))
        .map(|number| folder.join(format!("{number}.png")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_looked_for_only_in_folders_dcc_names() {
        let mut run = TestRun {
            id: "test-0123456789abcdef0123456789abcdef".into(),
            shots: 40,
            ..Default::default()
        };
        let found = shots(&run);
        assert_eq!(found.len(), 8);
        assert!(found[0].ends_with("test-shots/test-0123456789abcdef0123456789abcdef/1.png"));
        run.id = "test-../../../../etc/passwd".into();
        assert!(shots(&run).is_empty());
    }
}
