//! `dcc_test_start` on a published environment: finds its address (the
//! commit's deploy, or what the project's command prints), gets the page
//! past a protected deploy, and learns where the deploy sends it, which is
//! where the project's test account may sign in.

use std::time::Duration;

use dcc_core::domain::project_testing::{ProjectTesting, TestAddress, TestEnvironment};
use dcc_core::domain::test_run::{TestDeploy, TestDeployState, TestFlowStatus, TestRunPhase};
use dcc_infra::forge::github_commit_deploy::{find, look, CommitDeployment};
use dcc_infra::forge::github_read_run::GithubTarget;
use dcc_infra::project_testing::CheckoutHead;
use dcc_infra::test_environments::KeptEnvironment;
use dcc_infra::test_pass::{beside, pass};
use dcc_tauri::state::SessionCommandState;
use tokio::time::Instant;

use super::test_run_tools::{close, record, Place, START, STOPPED};
use super::{BrowserMcpBridge, TokenBinding};
use crate::browser_commands::landing::{landed, open_with_cookies};
use crate::test_deploy::{address_of, wait, Waited};
use crate::test_runs::test_runs;

/// How long one call waits for a deploy; the next goes on from there.
const CALL_WAIT: Duration = Duration::from_secs(4 * 60);

/// What came of looking for the address.
pub(super) enum Step {
    At(String),
    /// Told to the agent; the test goes on, with no page yet.
    Later(String),
    /// The command gave no address: the agent may fix it.
    Broken(String),
}

/// None for an environment whose address is known.
pub(super) fn is_looked_for(environment: Option<&TestEnvironment>) -> bool {
    environment.is_some_and(|environment| {
        matches!(
            environment.address,
            TestAddress::Deploy { .. } | TestAddress::Command { .. }
        )
    })
}

/// The project's command that prints the address, for the card.
pub(super) fn command(environment: Option<&TestEnvironment>) -> Option<String> {
    match &environment?.address {
        TestAddress::Command { command } => Some(command.trim().to_string()),
        _ => None,
    }
}

pub(super) async fn kept(project_id: &str, environment: Option<&TestEnvironment>) -> KeptEnvironment {
    let Some(environment) = environment else {
        return KeptEnvironment::default();
    };
    let store = crate::test_account_store::store();
    dcc_infra::test_environments::load(store.as_ref(), project_id, environment)
        .await
        .unwrap_or_default()
}

async fn github(sessions: &SessionCommandState, project_id: &str) -> Result<GithubTarget, String> {
    let (db, project) = (sessions.database_file().to_path_buf(), project_id.to_string());
    tokio::task::spawn_blocking(move || {
        crate::github_tool_repo::resolve_target(&db, Some(&project))
    })
    .await
    .map_err(|error| error.to_string())?
}

async fn find_now(
    target: &GithubTarget,
    sha: &str,
    environment: &str,
) -> Result<Result<CommitDeployment, Vec<String>>, String> {
    let (target, sha, environment) = (target.clone(), sha.to_string(), environment.to_string());
    tokio::task::spawn_blocking(move || find(&target, &sha, &environment))
        .await
        .map_err(|error| error.to_string())?
}

/// Before the person is asked: a commit nobody pushed has no deploy, and a
/// test is no leave to push it.
pub(super) async fn check(
    sessions: &SessionCommandState,
    place: &Place,
    environment: Option<&TestEnvironment>,
    head: &CheckoutHead,
) -> Result<(), String> {
    let Some(TestEnvironment { name, address: TestAddress::Deploy { environment }, .. }) = environment
    else {
        return Ok(());
    };
    if head.sha.is_empty() {
        return Err(format!("“{name}” is a commit's deploy, and this task has no commit yet"));
    }
    if head.pushed {
        return Ok(());
    }
    let target = github(sessions, &place.project_id).await?;
    match find_now(&target, &head.sha, environment).await? {
        Err(others) if others.is_empty() => Err(format!(
            "“{name}” is the deploy of this task's commit, and commit {} was not pushed yet, so there is none. A test is no permission to push: push only if the person asked for it or lets you; otherwise test locally, or say it was not tested there.",
            head.sha.chars().take(7).collect::<String>()
        )),
        _ => Ok(()),
    }
}

/// Finds the address of the test `id`, keeping its card up to date.
pub(super) async fn address(
    sessions: &SessionCommandState,
    place: &Place,
    id: &str,
    environment: &TestEnvironment,
    head: &CheckoutHead,
    ends: Instant,
) -> Result<Step, String> {
    let until = ends.min(Instant::now() + CALL_WAIT);
    let wanted = || test_runs().is_live(id);
    let github_name = match &environment.address {
        TestAddress::Deploy { environment } => environment,
        TestAddress::Command { command } => {
            let env = super::test_run_tools::run_env(sessions, place).await;
            let found = address_of(command, &place.checkout, &env, until, wanted).await;
            return match found {
                Ok(url) => {
                    let live = test_runs()
                        .change(id, |live| live.run.url = url.clone())
                        .ok_or(STOPPED)?;
                    record(sessions, &live).await?;
                    Ok(Step::At(url))
                }
                Err(_) if !wanted() => Err(STOPPED.to_string()),
                Err(error) => Ok(Step::Broken(error)),
            };
        }
        _ => return Err("this environment has its own address".to_string()),
    };
    let live = test_runs()
        .change(id, |live| {
            live.run.deploy.state = TestDeployState::Waiting;
            live.waiting_since.get_or_insert_with(Instant::now);
        })
        .ok_or(STOPPED)?;
    record(sessions, &live).await?;
    let since = live.waiting_since.unwrap_or_else(Instant::now);
    let waited = match github(sessions, &place.project_id).await {
        Ok(target) => {
            wait(
                github_name,
                since,
                until,
                wanted,
                || find_now(&target, &head.sha, github_name),
                |deployment| {
                    let target = target.clone();
                    async move {
                        tokio::task::spawn_blocking(move || look(&target, deployment))
                            .await
                            .map_err(|error| error.to_string())?
                    }
                },
            )
            .await
        }
        Err(error) => Err(error),
    };
    let seconds = since.elapsed().as_secs() as u32;
    let (deploy, told) = match waited {
        Ok(Waited::Ready { production: true, .. }) if !environment.production => (
            TestDeploy {
                state: TestDeployState::Missing,
                waited: seconds,
                ..Default::default()
            },
            format!(
                "GitHub marks this deploy as the live site's, and “{}” is written as a test environment, so DCC did not open it. The person corrects it in DCC › Skills › Tests",
                environment.name
            ),
        ),
        Ok(Waited::Ready { url, .. }) => {
            let live = test_runs()
                .change(id, |live| {
                    live.run.url = url.clone();
                    live.run.deploy.state = TestDeployState::Ready;
                    live.run.deploy.waited = seconds;
                })
                .ok_or(STOPPED)?;
            record(sessions, &live).await?;
            return Ok(Step::At(url));
        }
        Ok(Waited::NotYet) => {
            return Ok(Step::Later(format!(
                "Test {id} is on, in “{}”, and the deploy of commit {} is still on its way ({seconds}s so far): there is no page yet. Call {START} again now with the same flows and environment and DCC goes on waiting; the person already agreed. Do not look for the deploy yourself.",
                environment.name, live.run.commit
            )))
        }
        Ok(Waited::Stopped) => return Err(STOPPED.to_string()),
        Ok(Waited::Over(deploy, told)) => (deploy, told),
        Err(error) => (
            TestDeploy {
                state: TestDeployState::Missing,
                waited: seconds,
                ..Default::default()
            },
            error,
        ),
    };
    let mut live = test_runs().end(id).ok_or(STOPPED)?;
    for flow in &mut live.run.flows {
        flow.status = TestFlowStatus::Blocked;
    }
    let failed = deploy.state == TestDeployState::Failed;
    live.run.deploy = deploy;
    close(sessions, live, TestRunPhase::Blocked).await;
    Err(format!(
        "Nothing was tested: {told}. The person sees it on the test's card. {}",
        if failed {
            "If your change broke the build, fix it; a new deploy needs a new push, which this test does not allow by itself."
        } else {
            "Test locally instead if that shows the change, or say it was not tested there."
        }
    ))
}

fn origin(url: &str) -> Option<String> {
    url::Url::parse(url)
        .ok()
        .map(|url| url.origin().ascii_serialization())
}

/// The sites of the environments written as live.
fn live_sites(testing: &ProjectTesting) -> Vec<String> {
    testing
        .environments
        .iter()
        .filter(|environment| environment.production)
        .filter_map(|environment| origin(&environment.url()?))
        .collect()
}

/// Where a test may act as on its own environment: the address it opened
/// and, for a deploy, the one beside it that the deploy sent the page to.
fn own_sites(
    testing: &ProjectTesting,
    environment: &TestEnvironment,
    url: &str,
    landed: Option<&str>,
) -> Vec<String> {
    let live = live_sites(testing);
    let Some(own) = origin(url).filter(|_| !environment.production) else {
        return Vec::new();
    };
    let deploy = matches!(environment.address, TestAddress::Deploy { .. });
    let sent = landed
        .filter(|sent| deploy && *sent != own && beside(&own, sent))
        .map(str::to_string);
    [Some(own), sent]
        .into_iter()
        .flatten()
        .filter(|site| !live.contains(site))
        .collect()
}

/// The page is open at `url`: past a protected deploy, and where it stays.
/// What comes back is for the agent.
pub(super) async fn arrive(
    bridge: &BrowserMcpBridge,
    binding: &TokenBinding,
    id: &str,
    testing: &ProjectTesting,
    environment: &TestEnvironment,
    kept: &KeptEnvironment,
    url: &str,
) -> String {
    let page = bridge
        .browser
        .page(&binding.workspace_id, Some(&binding.session_id));
    let (task, session) = (&binding.workspace_id, &binding.session_id);
    let mut told = String::new();
    if let Some(header) = kept.header() {
        let past = match pass(url, header).await {
            Ok(cookies) if cookies.is_empty() => Ok(()),
            Ok(cookies) => {
                open_with_cookies(&page, &bridge.sessions, task, session, cookies, url).await
            }
            Err(error) => Err(error),
        };
        if let Err(error) = past {
            told.push_str(&format!("The environment's access header did not open it: {error}. If the page asks for access, do not try another way: report the flows as not_tested and tell the person to check the header in DCC › Skills › Tests.\n"));
        }
    }
    let sent = landed(&page, &bridge.sessions, task, session).await;
    let own = own_sites(testing, environment, url, sent.as_deref());
    if let Some(sent) = sent.filter(|sent| !own.contains(sent) && Some(sent) != origin(url).as_ref())
    {
        told.push_str(&format!("The page went on to {sent}, which is not this environment's own address. If that is a live site, only look at it; if it asks for access, only the person has it.\n"));
    }
    let deploy = matches!(environment.address, TestAddress::Deploy { .. });
    test_runs().change(id, |live| {
        if deploy {
            live.deploy_origins = own.clone();
        }
        live.origins = own;
    });
    told
}

/// What the agent must know of testing there.
pub(super) fn about(environment: &TestEnvironment, head: &CheckoutHead, unasked: bool) -> String {
    let mut out = String::new();
    if matches!(environment.address, TestAddress::Deploy { .. }) {
        out.push_str(&format!(
            "This is the deploy of commit {}.",
            head.sha.chars().take(7).collect::<String>()
        ));
        if head.changed > 0 {
            out.push_str(&format!(
                " {} file(s) changed here since are not in it: do not call them tested.",
                head.changed
            ));
        }
        out.push('\n');
    }
    if unasked {
        out.push_str("The person lets you send and pay here without asking, because its payments and data are for testing: fill in the payment and click it yourself, to the end of the flow; this is their answer to the general rule of leaving payments to them. Pay only with the test card the payment provider publishes, never a real one, and use no real person's data. Deleting still asks them, and so does any other site.\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn environment(address: TestAddress, production: bool) -> TestEnvironment {
        TestEnvironment {
            name: "Homologação".into(),
            address,
            production,
        }
    }

    #[test]
    fn a_test_owns_the_deploy_and_where_it_sends_the_page_and_no_live_site() {
        let preview = environment(TestAddress::Deploy { environment: "Preview".into() }, false);
        let url = "https://loja-a1.vercel.app/";
        let branch = "https://loja-git-pix.vercel.app";
        let mut testing = ProjectTesting::default();
        let own = |testing: &ProjectTesting, to: Option<&str>| own_sites(testing, &preview, url, to);
        assert_eq!(own(&testing, None), ["https://loja-a1.vercel.app"]);
        assert_eq!(own(&testing, Some(branch)), ["https://loja-a1.vercel.app", branch]);
        assert_eq!(own(&testing, Some("https://vercel.com")).len(), 1);
        // Sent to an address the project says is live.
        testing.environments = vec![environment(TestAddress::Url { url: format!("{branch}/x") }, true)];
        assert_eq!(own(&testing, Some(branch)), ["https://loja-a1.vercel.app"]);
        // A fixed site owns itself alone, and a live one nothing.
        let site = environment(TestAddress::Url { url: url.into() }, false);
        assert_eq!(own_sites(&testing, &site, url, Some(branch)).len(), 1);
        let live = environment(TestAddress::Url { url: url.into() }, true);
        assert!(own_sites(&testing, &live, url, None).is_empty());
    }

    #[test]
    fn the_agent_hears_what_the_deploy_does_not_have() {
        let preview = environment(TestAddress::Deploy { environment: "Preview".into() }, false);
        let head = CheckoutHead { sha: "4f1c2a9d00".into(), pushed: true, changed: 2 };
        let told = about(&preview, &head, false);
        assert!(told.contains("commit 4f1c2a9.") && told.contains("2 file(s)"));
        assert!(!told.contains("without asking"));
        assert!(about(&preview, &head, true).contains("Deleting still asks"));
    }
}
