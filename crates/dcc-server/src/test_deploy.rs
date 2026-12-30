//! Where a test on a published environment opens: the deploy of the very
//! commit the task is on, waited for with few GitHub reads, or the address
//! a command of the project prints.

use std::future::Future;
use std::time::Duration;

use dcc_core::domain::browser::validate_browser_url;
use dcc_core::domain::test_run::{TestDeploy, TestDeployState};
use dcc_infra::forge::github_commit_deploy::{CommitDeployment, DeployLook};
use tokio::time::Instant;

use crate::test_app::TestApp;

/// One read each time; a build takes minutes.
const LOOK_EVERY: Duration = Duration::from_secs(15);
/// The service opens the deployment on GitHub soon after the push.
const APPEARS_WITHIN: Duration = Duration::from_secs(120);
/// Past this a deploy is not coming.
const GIVE_UP: Duration = Duration::from_secs(40 * 60);
/// GitHub may fail to answer now and then.
const MAX_MISSES: u32 = 3;
const COMMAND_LOOK: Duration = Duration::from_millis(250);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Waited {
    Ready { url: String, production: bool },
    /// Still on its way when this call's time was over.
    NotYet,
    /// It failed or never came: what the card shows, and what to tell.
    Over(TestDeploy, String),
    /// The test is no longer wanted.
    Stopped,
}

type Found = Result<CommitDeployment, Vec<String>>;

/// Waits for the deployment `find` gives and the state `look` reads of it.
/// `since`: when the test began to wait; `until`: when this call must end.
pub async fn wait<F, L, Finding, Looking>(
    environment: &str,
    since: Instant,
    until: Instant,
    wanted: impl Fn() -> bool,
    find: F,
    look: L,
) -> Result<Waited, String>
where
    F: Fn() -> Finding,
    L: Fn(u64) -> Looking,
    Finding: Future<Output = Result<Found, String>>,
    Looking: Future<Output = Result<DeployLook, String>>,
{
    let mut known: Option<CommitDeployment> = None;
    let mut misses = 0;
    let over = |state: TestDeployState, note: String, link: String, told: String| {
        let deploy = TestDeploy {
            state,
            waited: since.elapsed().as_secs() as u32,
            note,
            link,
        };
        Ok(Waited::Over(deploy, told))
    };
    loop {
        if !wanted() {
            return Ok(Waited::Stopped);
        }
        let answer = match &known {
            Some(one) => look(one.id).await.map(Some),
            None => match find().await {
                Ok(Ok(one)) => {
                    known = Some(one);
                    misses = 0;
                    continue;
                }
                Ok(Err(others)) => {
                    if since.elapsed() >= APPEARS_WITHIN {
                        let told = if others.is_empty() {
                            format!("GitHub shows no deploy of this commit. The service that deploys this project may not report to GitHub, or this branch has no “{environment}” deploy")
                        } else {
                            format!("this commit has no “{environment}” deploy on GitHub; it has: {}. The environment's name is changed in DCC › Skills › Tests", others.join(", "))
                        };
                        return over(TestDeployState::Missing, others.join(", "), String::new(), told);
                    }
                    Ok(None)
                }
                Err(error) => Err(error),
            },
        };
        match answer {
            Ok(Some(DeployLook::Ready { url })) => {
                return Ok(Waited::Ready {
                    url,
                    production: known.is_some_and(|one| one.production),
                })
            }
            Ok(Some(DeployLook::Failed { note, link })) => {
                let mut told = "the deploy of this commit failed".to_string();
                for part in [&note, &link] {
                    if !part.is_empty() {
                        told.push_str(&format!(": {part}"));
                    }
                }
                return over(TestDeployState::Failed, note, link, told);
            }
            Ok(Some(DeployLook::NoAddress)) => {
                return over(
                    TestDeployState::Missing,
                    String::new(),
                    String::new(),
                    "the deploy of this commit is ready, but GitHub gives no address for it".into(),
                )
            }
            Ok(_) => misses = 0,
            Err(error) => {
                misses += 1;
                if misses >= MAX_MISSES {
                    return Err(format!("GitHub did not answer about this commit's deploy: {error}"));
                }
            }
        }
        if since.elapsed() >= GIVE_UP {
            return over(
                TestDeployState::Missing,
                String::new(),
                String::new(),
                format!("the deploy was not ready after {} minutes", GIVE_UP.as_secs() / 60),
            );
        }
        if Instant::now() + LOOK_EVERY > until {
            return Ok(Waited::NotYet);
        }
        // Looked at in small steps, so "Parar" is heard at once.
        let next = Instant::now() + LOOK_EVERY;
        while Instant::now() < next && wanted() {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
}

/// The last address `output` has.
fn printed(output: &str) -> Option<String> {
    output
        .split(|one: char| one.is_whitespace() || one.is_control() || "\"'<>()[]{}`,".contains(one))
        .rev()
        // A color's code may be stuck to it.
        .filter_map(|word| {
            let at = word.find("https://").or_else(|| word.find("http://"))?;
            Some(&word[at..])
        })
        .map(|word| word.trim_end_matches(['.', ';', ':']))
        .find(|word| validate_browser_url(word).is_ok())
        .map(str::to_string)
}

/// Runs the project's command and reads the address it prints.
pub async fn address_of(
    command: &str,
    folder: &str,
    env: &[(String, String)],
    until: Instant,
    wanted: impl Fn() -> bool,
) -> Result<String, String> {
    let app = TestApp::start(command, folder, env)?;
    let ended = loop {
        if !wanted() {
            return Err("the test was stopped".to_string());
        }
        if let Some(ok) = app.finished() {
            break Some(ok);
        }
        if Instant::now() >= until {
            break None;
        }
        tokio::time::sleep(COMMAND_LOOK).await;
    };
    // What it wrote last may still be on its way.
    tokio::time::sleep(COMMAND_LOOK).await;
    let output = app.output();
    let problem = match ended {
        Some(true) => match printed(&output) {
            Some(url) => return Ok(url),
            None => "the command printed no address",
        },
        Some(false) => "the command failed",
        None => "the command did not end in time",
    };
    Err(if output.is_empty() {
        problem.to_string()
    } else {
        format!("{problem}. It printed:\n{output}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn deployment(production: bool) -> Found {
        Ok(CommitDeployment { id: 7, production })
    }

    async fn run(
        minutes: u64,
        finds: Vec<Found>,
        looks: Vec<Result<DeployLook, String>>,
    ) -> (Result<Waited, String>, u32) {
        let calls = AtomicU32::new(0);
        let (found, looked) = (AtomicU32::new(0), AtomicU32::new(0));
        let next = |at: &AtomicU32, len: usize| {
            calls.fetch_add(1, Ordering::Relaxed);
            (at.fetch_add(1, Ordering::Relaxed) as usize).min(len - 1)
        };
        let since = Instant::now();
        let until = since + Duration::from_secs(minutes * 60);
        let result = wait(
            "Preview",
            since,
            until,
            || true,
            || {
                let one = finds[next(&found, finds.len())].clone();
                async move { Ok(one) }
            },
            |id| {
                assert_eq!(id, 7);
                let one = looks[next(&looked, looks.len())].clone();
                async move { one }
            },
        )
        .await;
        (result, calls.into_inner())
    }

    const URL: &str = "https://loja-a1.vercel.app";

    fn ready() -> Result<DeployLook, String> {
        Ok(DeployLook::Ready { url: URL.into() })
    }

    #[tokio::test(start_paused = true)]
    async fn it_waits_for_the_commits_own_deploy_with_few_reads() {
        let building = Ok(DeployLook::Building);
        let (waited, calls) = run(
            4,
            vec![Err(Vec::new()), deployment(false)],
            vec![building.clone(), Err("502".into()), building.clone(), ready()],
        )
        .await;
        assert_eq!(waited.unwrap(), Waited::Ready { url: URL.into(), production: false });
        assert_eq!(calls, 6);
        // The live site's own is known for what it is.
        let (live, _) = run(4, vec![deployment(true)], vec![ready()]).await;
        assert!(matches!(live.unwrap(), Waited::Ready { production: true, .. }));
        let (long, calls) = run(4, vec![deployment(false)], vec![building]).await;
        assert_eq!(long.unwrap(), Waited::NotYet);
        assert!(calls <= 18, "{calls}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_deploy_that_fails_or_never_comes_ends_the_wait() {
        let failed = DeployLook::Failed { note: "Build failed".into(), link: "https://v.test/1".into() };
        let (waited, _) = run(4, vec![deployment(false)], vec![Ok(failed)]).await;
        let Ok(Waited::Over(deploy, told)) = waited else { panic!() };
        assert_eq!((deploy.state, deploy.link.as_str()), (TestDeployState::Failed, "https://v.test/1"));
        assert!(told.contains("Build failed"));
        let (waited, calls) = run(4, vec![Err(vec!["Production".into()])], vec![ready()]).await;
        let Ok(Waited::Over(deploy, told)) = waited else { panic!() };
        assert_eq!(deploy.state, TestDeployState::Missing);
        assert!(deploy.waited >= 120 && calls <= 10, "{} {calls}", deploy.waited);
        assert!(told.contains("it has: Production"));
        let (waited, calls) = run(4, vec![deployment(false)], vec![Err("no".into())]).await;
        assert!(waited.is_err());
        assert_eq!(calls, 1 + MAX_MISSES);
    }

    #[test]
    fn the_address_is_the_last_one_printed() {
        let output = "Docs: https://docs.test\nDeployed to \u{1b}[32mhttps://loja-pr-3.test/\u{1b}[0m.\n";
        assert_eq!(printed(output).as_deref(), Some("https://loja-pr-3.test/"));
        assert_eq!(printed("http://loja.test https://a:b@loja.test"), None);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_command_gives_an_address_or_says_what_it_printed() {
        let until = Instant::now() + Duration::from_secs(20);
        let folder = std::env::temp_dir().to_string_lossy().to_string();
        let ask = |command: &'static str| {
            let folder = folder.clone();
            async move { address_of(command, &folder, &[], until, || true).await }
        };
        assert_eq!(ask("echo https://pr-3.test").await.unwrap(), "https://pr-3.test");
        let failed = ask("echo no token; exit 3").await.unwrap_err();
        assert!(failed.contains("failed") && failed.contains("no token"), "{failed}");
        assert!(ask("true").await.unwrap_err().contains("no address"));
    }
}
