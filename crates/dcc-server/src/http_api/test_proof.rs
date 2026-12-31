//! Taking a test's result to the task's pull request (`dcc_core::domain::
//! test_proof`): what the person sees before it goes, the comment itself,
//! and the two times it goes without a click — the pull request opened and
//! the person had chosen to take it, or the task is delivered without
//! asking and the repository is private. What became of it stays in the
//! test's own record, so every window shows the same.

use std::collections::HashSet;
use std::path::{Path as FilePath, PathBuf};

use dcc_core::domain::forge::ForgeCliProvider;
use dcc_core::domain::session::{SessionId, TurnId};
use dcc_core::domain::test_proof::{
    proof_text, ProofFiles, ProofLanguage, ProofPick, TestProof, TestProofState, TestVideoState,
};
use dcc_core::domain::test_run::{TestRun, TestRunPhase};
use dcc_core::domain::timeline::project_session;
use dcc_core::domain::workspace::WorkspaceId;
use dcc_core::ports::{SessionEventRepo, SessionRepo, WorkspaceRepo};
use dcc_infra::forge::github_proof::{self, Place};
use dcc_infra::forge::{cli_copy, context::resolve_workspace_forge_context};

use super::*;
use crate::code_programs::ensure_gh_sends_files;
use crate::test_runs::{shot_path, shots_folder, video_path};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Act {
    /// What the person sees before sending.
    Look,
    /// Now, or when the pull request opens.
    Send,
    /// "Não levar".
    Forget,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Input {
    session_id: String,
    #[serde(flatten)]
    asked: Asked,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Asked {
    act: Act,
    #[serde(default)]
    pick: ProofPick,
    /// "Baixar e levar ao PR": DCC gets a GitHub CLI of its own.
    #[serde(default)]
    install: bool,
}

/// A test as the conversation shows it.
struct Known {
    session: SessionId,
    turn: TurnId,
    run: TestRun,
}

fn shown(session: &SessionId, events: &[dcc_core::domain::session::SessionEventRecord]) -> Vec<Known> {
    project_session(events, &session.0)
        .into_iter()
        .filter_map(|row| {
            Some(Known {
                session: session.clone(),
                turn: TurnId(row.delegation_turn_id?),
                run: row.test_run?,
            })
        })
        .collect()
}

async fn tests_of(backend: &HttpBackend, session: &SessionId) -> Result<Vec<Known>, String> {
    let events = SessionEventRepo::list_events_by_session(&backend.sessions, session)
        .await
        .map_err(|error| error.to_string())?;
    Ok(shown(session, &events))
}

/// The tests of every conversation of the task.
async fn tests_of_task(backend: &HttpBackend, task: &str) -> Result<Vec<Known>, String> {
    let file = backend.sessions.database_file().to_path_buf();
    let task = WorkspaceId(task.to_string());
    let sessions = tokio::task::spawn_blocking(move || {
        dcc_infra::db::SqliteSessionRepo::open(file)
            .and_then(|repo| repo.list_session_ids_for_workspace_scope(&[task]))
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())??;
    let mut all = Vec::new();
    for session in sessions {
        all.extend(tests_of(backend, &session).await?);
    }
    Ok(all)
}

async fn keep(backend: &HttpBackend, known: &Known, proof: TestProof) -> Result<TestProof, String> {
    let mut run = known.run.clone();
    run.proof = proof.clone();
    backend
        .sessions
        .record_test_run(&known.session, &known.turn, run)
        .await
        .map_err(|error| error.to_string())?;
    Ok(proof)
}

/// The repository of the task of this conversation and, when it has one,
/// its pull request (number 0 without).
async fn place(backend: &HttpBackend, session: &SessionId) -> Result<Place, String> {
    let session = SessionRepo::get_session(&backend.sessions, session)
        .await
        .map_err(|error| error.to_string())?
        .ok_or("this conversation is not known to DCC")?;
    let file = backend.sessions.database_file().to_path_buf();
    let task = dcc_infra::db::SqliteWorkspaceRepo::open(&file)
        .map_err(|error| error.to_string())?
        .get_workspace(&session.workspace_id)
        .await
        .map_err(|error| error.to_string())?
        .ok_or("this conversation's task is not known to DCC")?;
    let root = crate::diagnostics_tool::working_directory(&session, &task);
    let status = dcc_infra::workspace_git::workspace_pr_status(&file, &root, None, None).await?;
    tokio::task::spawn_blocking(move || {
        let context = resolve_workspace_forge_context(&file, &root, None)?
            .filter(|context| context.provider == ForgeCliProvider::Github)
            .ok_or("only a GitHub pull request takes a test's result for now")?;
        Ok(Place {
            root,
            host: context.host,
            namespace: context.namespace,
            repo: context.repo,
            login: context.effective_login,
            // A closed one is not where the work went.
            number: status
                .number
                .filter(|_| {
                    let state = status.state.as_deref().unwrap_or_default();
                    !state.eq_ignore_ascii_case("closed")
                })
                .unwrap_or_default(),
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

/// One comment at a time for each test: a second click sends nothing.
struct Sending(String);

impl Sending {
    fn all() -> &'static Mutex<HashSet<String>> {
        static ALL: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
        ALL.get_or_init(Default::default)
    }

    fn begin(id: &str) -> Option<Self> {
        Self::all()
            .lock()
            .unwrap_or_else(|lock| lock.into_inner())
            .insert(id.to_string())
            .then(|| Self(id.to_string()))
    }
}

impl Drop for Sending {
    fn drop(&mut self) {
        Self::all()
            .lock()
            .unwrap_or_else(|lock| lock.into_inner())
            .remove(&self.0);
    }
}

/// The files that go, by the names people see on GitHub. One that is gone
/// is left out: the text says what was tested all the same.
fn gather(shots: &FilePath, run: &TestRun, pick: &ProofPick) -> Vec<(PathBuf, String, bool)> {
    let word = match pick.language {
        ProofLanguage::Pt => ("captura", "teste"),
        ProofLanguage::En => ("screenshot", "test"),
    };
    let mut numbers = pick.shots.clone();
    numbers.sort_unstable();
    numbers.dedup();
    let mut files: Vec<(PathBuf, String, bool)> = numbers
        .into_iter()
        .filter(|number| *number <= run.shots)
        .filter_map(|number| shot_path(shots, &run.id, number))
        .filter(|path| path.is_file())
        .enumerate()
        .map(|(at, path)| (path, format!("{}-{}.png", word.0, at + 1), false))
        .collect();
    if pick.video && run.video.state == TestVideoState::Kept {
        let video = video_path(shots, &run.id).filter(|path| path.is_file());
        // Last: what the forge refuses for its size leaves the rest there.
        files.extend(video.map(|path| (path, format!("{}.mp4", word.1), true)));
    }
    files
}

fn post(place: &Place, shots: &FilePath, run: &TestRun, pick: &ProofPick) -> Result<github_proof::Posted, String> {
    let folder = tempfile::tempdir().map_err(|error| error.to_string())?;
    let mut files = ProofFiles::default();
    let mut names = Vec::new();
    for (path, name, video) in gather(shots, run, pick) {
        std::fs::copy(&path, folder.path().join(&name)).map_err(|error| error.to_string())?;
        names.push(name.clone());
        if video {
            files.video = Some(name);
        } else {
            files.shots.push(name);
        }
    }
    let text = proof_text(run, &files, pick.language);
    let posted = github_proof::comment(place, folder.path(), &text, &names)?;
    if let Err(error) = github_proof::outdate_earlier(place, &posted.url) {
        eprintln!("[DCC] the earlier test results stay open on the pull request: {error}");
    }
    Ok(posted)
}

async fn send(
    backend: &HttpBackend,
    known: &Known,
    pick: ProofPick,
    install: bool,
) -> Result<TestProof, String> {
    let _sending = Sending::begin(&known.run.id).ok_or("this result is already on its way")?;
    if !known.run.can_prove() {
        return Err("this result can no longer be taken to the pull request".to_string());
    }
    let place = place(backend, &known.session).await?;
    let proof = |state, error: String| TestProof {
        state,
        number: place.number,
        error,
        pick: pick.clone(),
        ..Default::default()
    };
    if place.number == 0 {
        return keep(backend, known, proof(TestProofState::Waiting, String::new())).await;
    }
    if !pick.shots.is_empty() || pick.video {
        if install {
            if let Err(error) = ensure_gh_sends_files().await {
                return keep(backend, known, proof(TestProofState::Failed, error)).await;
            }
        }
        let sends = tokio::task::spawn_blocking(cli_copy::sends_files);
        if !sends.await.unwrap_or(false) {
            return keep(backend, known, proof(TestProofState::OldCli, String::new())).await;
        }
    }
    let shots = shots_folder(backend.sessions.database_file());
    let posted = {
        let (place, run, pick) = (place.clone(), known.run.clone(), pick.clone());
        tokio::task::spawn_blocking(move || post(&place, &shots, &run, &pick))
            .await
            .map_err(|error| error.to_string())?
    };
    let proof = match posted {
        Ok(posted) => TestProof {
            url: posted.url,
            ..proof(TestProofState::Sent, posted.missing.unwrap_or_default())
        },
        Err(error) => proof(TestProofState::Failed, error),
    };
    keep(backend, known, proof).await
}

pub(super) async fn act(
    State(backend): State<Arc<HttpBackend>>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(input): Json<Input>,
) -> Result<Json<Value>, HttpApiError> {
    take(backend, input.session_id, id, input.asked).await
}

pub(super) async fn take(
    backend: Arc<HttpBackend>,
    session: String,
    id: String,
    input: Asked,
) -> Result<Json<Value>, HttpApiError> {
    let session = SessionId(session);
    let known = tests_of(&backend, &session)
        .await
        .map_err(HttpApiError::internal)?
        .into_iter()
        .find(|known| known.run.id == id)
        .ok_or_else(|| HttpApiError::not_found("this test is not in this conversation"))?;
    match input.act {
        Act::Look => {
            let place = place(&backend, &session)
                .await
                .map_err(HttpApiError::bad_request)?;
            let repository = format!("{}/{}", place.namespace, place.repo);
            let number = place.number;
            let private = tokio::task::spawn_blocking(move || github_proof::is_private(&place))
                .await
                .map_err(|error| HttpApiError::internal(error.to_string()))?
                .map_err(HttpApiError::bad_request)?;
            Ok(Json(json!({
                "number": number,
                "repository": repository,
                "private": private,
            })))
        }
        Act::Send => {
            // Apart from the request: a window that closes stops nothing.
            let task = backend.clone();
            let sent = tokio::spawn(async move {
                send(&task, &known, input.pick, input.install).await
            })
            .await
            .map_err(|error| HttpApiError::internal(error.to_string()))?;
            sent.map(|proof| Json(json!(proof)))
                .map_err(HttpApiError::bad_request)
        }
        Act::Forget => {
            // On its way: the click came too late.
            let _sending = Sending::begin(&id).ok_or_else(|| {
                HttpApiError::Conflict("this result is already on its way".into(), json!({}))
            })?;
            if known.run.proof.state == TestProofState::Sent {
                return Err(HttpApiError::Conflict("this result is already there".into(), json!({})));
            }
            keep(&backend, &known, TestProof::default())
                .await
                .map(|proof| Json(json!(proof)))
                .map_err(HttpApiError::internal)
        }
    }
}

/// The task's pull request opened: what the person chose to take goes now.
pub(super) fn request_opened(backend: &Arc<HttpBackend>, task: &str) {
    let (backend, task) = (backend.clone(), task.to_string());
    crate::runtime::spawn(async move {
        let known = match tests_of_task(&backend, &task).await {
            Ok(known) => known,
            Err(error) => return eprintln!("[DCC] the tests of {task} were not read: {error}"),
        };
        let waiting = known
            .iter()
            .filter(|known| known.run.proof.state == TestProofState::Waiting && known.run.can_prove());
        for known in waiting {
            if let Err(error) = send(&backend, known, known.run.proof.pick.clone(), false).await {
                eprintln!("[DCC] a test's result did not go to the pull request: {error}");
            }
        }
    });
}

/// The task's last result when it may go without a click.
fn goes_alone(mut known: Vec<Known>) -> Option<Known> {
    known.sort_by(|one, other| one.run.started_at.cmp(&other.run.started_at));
    known.pop().filter(|known| {
        known.run.phase == TestRunPhase::Passed
            && known.run.can_prove()
            && known.run.proof.state == TestProofState::None
    })
}

/// The task was delivered without asking: its last result goes with it.
/// Never to a public repository, where anyone would see the pictures.
pub(super) async fn delivered_alone(
    backend: &Arc<HttpBackend>,
    task: &str,
    language: ProofLanguage,
) -> Result<(), String> {
    let Some(known) = goes_alone(tests_of_task(backend, task).await?) else {
        return Ok(());
    };
    let place = place(backend, &known.session).await?;
    if place.number == 0 {
        return Ok(());
    }
    let private = tokio::task::spawn_blocking(move || github_proof::is_private(&place))
        .await
        .map_err(|error| error.to_string())??;
    if private {
        let pick = known.run.whole(language);
        send(backend, &known, pick, false).await?;
    }
    Ok(())
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct AloneInput {
    language: ProofLanguage,
}

/// The app's window delivered it (`deliver_auto`).
pub(super) async fn alone(
    State(backend): State<Arc<HttpBackend>>,
    axum::extract::Path(task): axum::extract::Path<String>,
    Json(input): Json<AloneInput>,
) -> Result<Json<Value>, HttpApiError> {
    delivered_alone(&backend, &task, input.language)
        .await
        .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::test_proof::TestVideo;

    const ID: &str = "test-0123456789abcdef0123456789abcdef";

    fn run() -> TestRun {
        TestRun {
            id: ID.into(),
            phase: TestRunPhase::Passed,
            shots: 3,
            video: TestVideo {
                state: TestVideoState::Kept,
                seconds: 9,
            },
            ..Default::default()
        }
    }

    #[test]
    fn only_what_was_picked_and_is_still_there_goes() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join(ID);
        std::fs::create_dir_all(&folder).unwrap();
        for file in ["1.png", "3.png", "video.mp4"] {
            std::fs::write(folder.join(file), b"x").unwrap();
        }
        let names = |pick: ProofPick| -> Vec<(String, String)> {
            gather(dir.path(), &run(), &pick)
                .into_iter()
                .map(|(path, name, _)| (path.file_name().unwrap().to_string_lossy().into(), name))
                .collect()
        };
        let pick = |shots: &[u32], video| ProofPick {
            shots: shots.to_vec(),
            video,
            ..Default::default()
        };
        assert_eq!(
            names(pick(&[3, 2, 1, 3, 9], true)),
            [
                ("1.png".into(), "captura-1.png".into()),
                ("3.png".into(), "captura-2.png".into()),
                ("video.mp4".into(), "teste.mp4".into()),
            ]
        );
        assert_eq!(names(pick(&[3], false)).len(), 1);
        assert!(names(pick(&[], false)).is_empty());
    }

    #[test]
    fn alone_goes_only_the_last_result_when_it_passed_on_this_code() {
        let one = |started: &str, change: fn(&mut TestRun)| {
            let mut run = run();
            run.started_at = started.into();
            change(&mut run);
            Known {
                session: SessionId("s".into()),
                turn: TurnId("t".into()),
                run,
            }
        };
        let goes = |known| goes_alone(known).is_some();
        assert!(goes(vec![
            one("2026-12-31T10:00:00Z", |_| {}),
            one("2026-12-31T09:00:00Z", |run| run.phase = TestRunPhase::Failed),
        ]));
        assert!(!goes(vec![
            one("2026-12-31T09:00:00Z", |_| {}),
            one("2026-12-31T10:00:00Z", |run| run.phase = TestRunPhase::Failed),
        ]));
        assert!(!goes(vec![one("a", |run| run.outdated = true)]));
        assert!(!goes(vec![one("a", |run| run.proof.state = TestProofState::Failed)]));
        assert!(!goes(vec![one("a", |run| run.proof.state = TestProofState::Sent)]));
        assert!(!goes(Vec::new()));
    }

    #[test]
    fn a_second_click_does_not_send_it_twice() {
        let first = Sending::begin("test-twice");
        assert!(first.is_some());
        assert!(Sending::begin("test-twice").is_none());
        drop(first);
        assert!(Sending::begin("test-twice").is_some());
    }
}
