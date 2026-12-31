//! The person's side of an agent's test in a conversation: the answers to
//! its card (`/api/v1/tests/:id/answer`) and the pictures kept beside this
//! Mac's database.

use std::path::PathBuf;
use std::time::Duration;

use dcc_core::domain::test_proof::{ProofLanguage, ProofPick, TestVideoState};
use dcc_core::domain::test_run::TestRun;
use serde::Deserialize;
use serde_json::{Value, json};

use super::desktop_api::{ApiError, DesktopApi};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestAnswer {
    Start,
    Decline,
    /// "Já fiz": what only the person could do is done.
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

    /// The code the page waits for: DCC types it there, and it is kept
    /// nowhere.
    pub fn give_test_code(&self, id: &str, code: &str) -> Result<(), ApiError> {
        self.post(&format!("/api/v1/tests/{id}/code"), &json!({ "code": code }))
            .map(|_| ())
    }

    fn proof(&self, id: &str, body: &Value) -> Result<Value, ApiError> {
        let path = format!("/api/v1/tests/{id}/proof");
        self.request_waiting("POST", &path, Some(body), PROOF_WAIT)
    }

    /// Where a test's result would go.
    pub fn look_at_proof(&self, id: &str, session: &str) -> Result<ProofLook, ApiError> {
        let look = self.proof(id, &json!({ "sessionId": session, "act": "look" }))?;
        serde_json::from_value(look).map_err(|error| ApiError::Failed(error.to_string()))
    }

    /// Its card reads what became of it from the test's own record.
    pub fn send_proof(&self, id: &str, session: &str, what: &ProofSend) -> Result<(), ApiError> {
        let body = match what {
            ProofSend::Send(pick) => json!({ "sessionId": session, "act": "send", "pick": pick }),
            ProofSend::Install(pick) => {
                json!({ "sessionId": session, "act": "send", "pick": pick, "install": true })
            }
            ProofSend::Forget => json!({ "sessionId": session, "act": "forget" }),
        };
        self.proof(id, &body).map(|_| ())
    }

    /// The task was delivered without asking: its last result goes along,
    /// where the repository is private.
    pub fn proof_goes_along(&self, task: &str, language: ProofLanguage) -> Result<(), ApiError> {
        self.request_waiting(
            "POST",
            &format!("/api/v1/workspaces/{task}/test-proof"),
            Some(&json!({ "language": language })),
            PROOF_WAIT,
        )
        .map(|_| ())
    }
}

/// The forge takes the pictures and the video one by one.
const PROOF_WAIT: Duration = Duration::from_secs(300);

/// Where a test's result would go: the pull request (0: none yet).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ProofLook {
    pub number: u32,
    pub repository: String,
    pub private: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProofSend {
    Send(ProofPick),
    /// With a GitHub CLI of DCC's own, downloaded first.
    Install(ProofPick),
    Forget,
}

/// The id names a folder: only the ones DCC makes.
pub fn is_ours(id: &str) -> bool {
    id.strip_prefix("test-").is_some_and(|rest| {
        rest.len() == 32 && rest.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

/// Every test's pictures and video, one folder each.
pub fn shots_folder() -> PathBuf {
    super::loader::database_path().with_file_name("test-shots")
}

/// This test's video and its poster, where it was recorded.
pub fn video(run: &TestRun) -> Option<(PathBuf, PathBuf)> {
    (run.video.state == TestVideoState::Kept && is_ours(&run.id)).then(|| {
        let folder = shots_folder().join(&run.id);
        (folder.join("video.mp4"), folder.join("video.png"))
    })
}

/// Where this test's pictures are, in the order they were taken.
pub fn shots(run: &TestRun) -> Vec<PathBuf> {
    if !is_ours(&run.id) {
        return Vec::new();
    }
    let folder = shots_folder().join(&run.id);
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
