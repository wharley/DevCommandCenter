//! A review that has the pull request's folder, from what the last round
//! left to what the next one needs: the record goes in as `history.md` with
//! the changes since, an answer that still holds is given again without a
//! run, an approval with holes is asked to settle them, and what came out
//! is kept.

use std::future::Future;
use std::path::Path;
use std::time::Duration;

use dcc_core::domain::pr_review::checkout::PullRequestToRead;
use dcc_core::domain::pr_review::checks::{self, ReadCheck};
use dcc_core::domain::pr_review::record::{
    finish_prompt, gaps, given_again, held_back, risky_files, round_rules, ReviewRecord, Told,
    HISTORY_FILE, SINCE_FILE,
};
use dcc_infra::forge::remote::resolve_workspace_forge_target;

use super::pr_review_checkout::ReviewFolder;
use super::session_commands::RunPullRequestReviewAgentInput;
use crate::state::{EphemeralRun, SessionCommandState, EPHEMERAL_CHECKOUT_INSTRUCTIONS};

/// How long a review that reads the whole pull request may take, and the
/// second question after it. The app and the way to a machine wait a little
/// longer than both.
const REVIEW_LIMIT: Duration = Duration::from_secs(15 * 60);
const FINISH_LIMIT: Duration = Duration::from_secs(6 * 60);

/// As much as a review may ask at once, in bytes.
const MAX_PROMPT: usize = 120_000;

/// `host/owner/name` of the checkout at `root`.
pub(crate) fn repository_key(root: &str) -> Option<String> {
    let target = resolve_workspace_forge_target(root).ok()??;
    let remote = target.remote;
    Some(format!("{}/{}/{}", remote.host, remote.namespace, remote.repo).to_ascii_lowercase())
}

/// What this round starts from.
struct Round {
    before: Option<ReviewRecord>,
    /// The pull request's files changed since the last commit read; none
    /// when the whole pull request is read.
    since: Option<Vec<String>>,
    risky: Vec<String>,
    /// The last answer, when it still holds.
    again: Option<String>,
}

fn round(folder: &ReviewFolder, pull: &PullRequestToRead, before: Option<ReviewRecord>) -> Round {
    let files: Vec<String> = folder
        .patches()
        .iter()
        .map(|(path, _)| path.clone())
        .collect();
    let mut round = Round {
        before,
        since: None,
        risky: Vec::new(),
        again: None,
    };
    // The same commit asked again is a second look at all of it.
    let moved = round
        .before
        .as_ref()
        .filter(|record| record.head != folder.head())
        .and_then(|record| folder.since(&record.head));
    if let (Some(record), Some(moved)) = (&round.before, moved) {
        let paths: Vec<String> = moved.iter().map(|(path, _)| path.clone()).collect();
        if !pull.asked
            && pull.checks.same_as(&record.failed)
            && record.still_holds(folder.change(), &pull.talk, &files, &paths)
        {
            round.again = given_again(&record.answer).ok();
        }
        let mine: Vec<(String, String)> = moved
            .into_iter()
            .filter(|(path, _)| files.contains(path))
            .collect();
        // Most of it changed: that is a new pull request to read.
        if !mine.is_empty() && mine.len() * 2 <= files.len().max(2) {
            let text: String = mine.iter().map(|(_, patch)| patch.as_str()).collect();
            if std::fs::write(folder.path().join(SINCE_FILE), text).is_ok() {
                round.risky = risky_files(&mine);
                round.since = Some(mine.into_iter().map(|(path, _)| path).collect());
            }
        }
    }
    if round.since.is_none() {
        round.risky = risky_files(folder.patches());
    }
    round
}

/// Writes what was said before; whether there was anything.
fn write_history(folder: &Path, before: Option<&ReviewRecord>, said: &str) -> bool {
    let record = before.map(ReviewRecord::markdown).unwrap_or_default();
    let text = format!("{record}\n{said}");
    !text.trim().is_empty() && std::fs::write(folder.join(HISTORY_FILE), text).is_ok()
}

/// Runs the review in `folder`. `asked` puts the reviewer's own method and
/// memory in front of a prompt.
pub(super) async fn review(
    state: &SessionCommandState,
    input: &RunPullRequestReviewAgentInput,
    pull: &PullRequestToRead,
    folder: ReviewFolder,
    asked: impl Fn(&str) -> String,
) -> Result<String, String> {
    let repository = repository_key(input.working_directory.trim());
    let path = folder.path().to_string_lossy().to_string();
    if pull.prompt.trim().is_empty() {
        return Err("Pull request review context is empty.".to_string());
    }
    let run = |prompt: String, limit: Duration| {
        let prompt = asked(&prompt);
        let fits = prompt.len() <= MAX_PROMPT;
        let turn = state.run_ephemeral_read_only_turn_until(
            path.clone(),
            input.provider_id.trim().to_string(),
            input.model.clone(),
            input.provider_runtime.clone(),
            input.effort.clone(),
            prompt,
            EphemeralRun {
                instructions: EPHEMERAL_CHECKOUT_INSTRUCTIONS,
                limit,
                ..EphemeralRun::default()
            },
        );
        async move {
            if !fits {
                return Err("Pull request review context is too large.".to_string());
            }
            turn.await.map_err(|error| error.to_string())
        }
    };
    let failed = || {
        let (db_path, root) = (state.db_path.clone(), input.working_directory.clone());
        let (pull, folder) = (pull.clone(), folder.path().to_path_buf());
        async move {
            tokio::task::spawn_blocking(move || {
                super::pr_review_checks::read(&db_path, root.trim(), &pull, &folder)
            })
            .await
            .unwrap_or_default()
        }
    };
    review_with(state, input, pull, &folder, repository, failed, run).await
}

/// The rounds themselves, with who reads the failed checks left to `failed`
/// and who answers a prompt to `run`.
async fn review_with<Failed, Answer>(
    state: &SessionCommandState,
    input: &RunPullRequestReviewAgentInput,
    pull: &PullRequestToRead,
    folder: &ReviewFolder,
    repository: Option<String>,
    failed: impl FnOnce() -> Failed,
    run: impl Fn(String, Duration) -> Answer,
) -> Result<String, String>
where
    Failed: Future<Output = Vec<ReadCheck>>,
    Answer: Future<Output = Result<String, String>>,
{
    let before = repository.as_deref().and_then(|repository| {
        state
            .pr_review_record(repository, pull.number)
            .inspect_err(|error| eprintln!("[DCC] review record unreadable: {error}"))
            .ok()
            .flatten()
    });
    let round = round(folder, pull, before);
    let keep = |record: &ReviewRecord| {
        let Some(repository) = repository.as_deref() else {
            return;
        };
        if let Err(error) = state.keep_pr_review_record(repository, pull.number, record) {
            eprintln!("[DCC] review record not kept: {error}");
        }
    };
    if let (Some(again), Some(before)) = (round.again, &round.before) {
        keep(&ReviewRecord {
            head: folder.head().to_string(),
            ..before.clone()
        });
        return Ok(again);
    }

    let history = write_history(folder.path(), round.before.as_ref(), &pull.history);
    let failed = failed().await;
    let prompt = format!(
        "{}{}{}",
        pull.prompt.trim(),
        round_rules(round.since.is_some(), history, &round.risky),
        checks::rules(&failed, &pull.checks.running, &pull.checks.passed)
    );
    let owed = |told: &Told| {
        let mut owed = gaps(told, round.before.as_ref(), &round.risky);
        owed.extend(checks::gaps(told, &failed));
        owed
    };
    let mut answer = run(prompt, REVIEW_LIMIT).await?;
    // An answer nobody can read is the caller's to tell; nothing is kept.
    let Ok(mut told) = Told::read(&answer) else {
        return Ok(answer);
    };
    let mut holes = owed(&told);
    if !holes.is_empty() {
        eprintln!(
            "[DCC] review of #{}: the approval has {} to settle",
            pull.number,
            holes.len()
        );
        match run(finish_prompt(&answer, &holes), FINISH_LIMIT).await {
            Ok(second) => {
                if let Ok(settled) = Told::read(&second) {
                    if settled.verdict.is_some() {
                        holes = owed(&settled);
                        (answer, told) = (second, settled);
                    }
                }
            }
            Err(error) => eprintln!("[DCC] review's second question: {error}"),
        }
        if !holes.is_empty() {
            answer = held_back(&answer, &holes)?;
            told.verdict = Some(dcc_core::domain::pr_review::verdict::Verdict::Undecided);
        }
    }

    let start = ReviewRecord::default();
    let last = round.before.as_ref().unwrap_or(&start);
    let (blockers, checked) = last.after(&told, round.since.as_deref());
    if let Some(agent) = input.agent_id.as_deref() {
        let lessons = last.learned(&blockers);
        if let (false, Ok(Some(project))) = (
            lessons.is_empty(),
            state.memory_project_of_root(input.working_directory.trim()),
        ) {
            for lesson in lessons {
                if let Err(error) = state.keep_review_lesson(agent, &project, pull.number, lesson) {
                    eprintln!("[DCC] review lesson not kept: {error}");
                }
            }
        }
    }
    keep(&ReviewRecord {
        head: folder.head().to_string(),
        change: folder.change().to_string(),
        talk: pull.talk.clone(),
        verdict: told
            .verdict
            .map(|verdict| verdict.tag().to_string())
            .unwrap_or_default(),
        answer: answer.clone(),
        blockers,
        checked,
        failed: pull.checks.failed_names(),
    });
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::super::pr_review_checkout::tests::{forge, prepared, pull, run as git, write};
    use super::*;
    use dcc_core::domain::agent::ReviewerPresetText;
    use std::cell::RefCell;

    struct Desk {
        dir: tempfile::TempDir,
        mine: std::path::PathBuf,
        state: SessionCommandState,
        input: RunPullRequestReviewAgentInput,
        prompts: RefCell<Vec<String>>,
    }

    impl Desk {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let (mine, _) = forge(dir.path());
            let root = dir.path().canonicalize().unwrap();
            let state =
                SessionCommandState::new_headless(root.join("state.sqlite"), root.join("data"));
            let agents = state
                .list_resident_agents(&ReviewerPresetText::default())
                .unwrap();
            let input = RunPullRequestReviewAgentInput {
                working_directory: mine.to_string_lossy().to_string(),
                provider_id: "fake".into(),
                model: None,
                provider_runtime: None,
                effort: None,
                prompt: String::new(),
                agent_id: Some(agents[0].id.clone()),
                pull_request: None,
            };
            Self {
                dir,
                mine,
                state,
                input,
                prompts: RefCell::default(),
            }
        }

        /// A commit of `text` in a file of the pull request's branch.
        fn push(&self, branch: &str, path: &str, text: &str) {
            let origin = self.dir.path().join("origin");
            git(&origin, &["checkout", "-q", branch]);
            write(&origin, path, text);
            git(&origin, &["add", "."]);
            git(&origin, &["commit", "-q", "-m", path]);
            git(&origin, &["checkout", "-q", "feature"]);
            if branch == "main" {
                git(&origin, &["merge", "-q", "--no-edit", "main"]);
            }
            let head = git(&origin, &["rev-parse", "HEAD"]);
            git(&origin, &["update-ref", "refs/pull/7/head", &head]);
        }

        /// One round, answered by `answers` in order; none may be left.
        async fn round(&self, answers: &[&str]) -> serde_json::Value {
            self.round_with(answers, &[]).await
        }

        /// The same with these checks failed, each with a log.
        async fn round_with(&self, answers: &[&str], failed: &[&str]) -> serde_json::Value {
            let mut pull = pull(None);
            pull.checks.failed = failed
                .iter()
                .map(|name| checks::FailedCheck {
                    name: name.to_string(),
                    link: None,
                })
                .collect();
            let logs: Vec<ReadCheck> = failed
                .iter()
                .map(|name| ReadCheck {
                    name: name.to_string(),
                    log: Some("checks/1.log".into()),
                    ending: "FAIL".into(),
                })
                .collect();
            let folder = prepared(self.dir.path(), &self.mine, &pull).unwrap();
            let left = RefCell::new(answers.iter());
            let run = |prompt: String, _| {
                self.prompts.borrow_mut().push(prompt);
                let answer = left.borrow_mut().next().expect("one run too many");
                async move { Ok(answer.to_string()) }
            };
            let place = Some("github.com/acme/app".to_string());
            let answer = review_with(
                &self.state,
                &self.input,
                &pull,
                &folder,
                place,
                || async { logs },
                run,
            )
            .await
            .unwrap();
            assert!(left.borrow_mut().next().is_none());
            serde_json::from_str(&answer).unwrap()
        }

        fn record(&self) -> ReviewRecord {
            self.state
                .pr_review_record("github.com/acme/app", 7)
                .unwrap()
                .unwrap()
        }
    }

    const OPEN: &str = r#"{"verdict":"request_changes","summary":"s","comments":[],
        "blockers":[{"path":"src/pay.rs","line":1,"problem":"pays twice","status":"open"}]}"#;
    const APPROVE: &str = r#"{"verdict":"approve","summary":"ok","comments":[]}"#;
    const PROVEN: &str = r#"{"verdict":"approve","summary":"ok","comments":[],
        "blockers":[{"id":"b1","status":"fixed","evidence":"src/pay.rs:1 pays once"}]}"#;

    #[tokio::test]
    async fn a_round_starts_from_the_last_and_an_open_problem_holds_the_approval() {
        let desk = Desk::new();
        desk.round(&[OPEN]).await;
        assert!(!desk.prompts.borrow()[0].contains(SINCE_FILE));
        assert_eq!(desk.record().blockers[0].id, "b1");

        // Approving over it is asked again, and does not pass without proof.
        desk.push("feature", "src/new.rs", "fn new() {}\n");
        let held = desk.round(&[APPROVE, APPROVE]).await;
        assert_eq!(held["verdict"], "undecided");
        assert!(held["summary"].as_str().unwrap().contains("src/pay.rs:1"));
        {
            let prompts = desk.prompts.borrow();
            assert!(prompts[1].contains(SINCE_FILE) && prompts[1].contains(HISTORY_FILE));
            assert!(prompts[2].contains("b1 is an open blocking problem"));
        }
        assert!(!desk.record().blockers[0].fixed);

        desk.push("feature", "src/pay.rs", "fn pay() { once() }\n");
        let passed = desk.round(&[PROVEN]).await;
        assert_eq!(passed["verdict"], "approve");
        assert!(desk.record().blockers[0].fixed);
    }

    #[tokio::test]
    async fn a_merge_of_the_base_gives_the_last_answer_again_without_a_run() {
        let desk = Desk::new();
        desk.round(&[APPROVE]).await;
        desk.push("main", "docs/other.md", "other\n");
        let again = desk.round(&[]).await;
        assert_eq!(
            (&again["verdict"], &again["reused"]),
            (&"approve".into(), &true.into())
        );
        // The commit counts as seen, and the person's click reads it anew.
        let folder = prepared(desk.dir.path(), &desk.mine, &pull(None)).unwrap();
        assert_eq!(desk.record().head, folder.head());
        assert!(desk.round(&[APPROVE]).await.get("reused").is_none());
    }

    #[tokio::test]
    async fn a_failed_check_is_explained_before_an_approval_and_is_news_after_one() {
        let desk = Desk::new();
        desk.round(&[APPROVE]).await;
        // Nothing else changed, but a check failed since.
        desk.push("main", "docs/other.md", "other\n");
        let held = desk.round_with(&[APPROVE, APPROVE], &["Tests"]).await;
        assert_eq!(held["verdict"], "undecided");
        assert!(held["summary"].as_str().unwrap().contains("Tests"));
        assert!(desk.prompts.borrow()[1].contains("checks/1.log"));
        assert_eq!(desk.record().failed, ["Tests"]);

        // The same failure after another merge of the base is no news.
        desk.push("main", "docs/more.md", "more\n");
        let again = desk.round_with(&[], &["Tests"]).await;
        assert_eq!(again["reused"], true);
    }
}
