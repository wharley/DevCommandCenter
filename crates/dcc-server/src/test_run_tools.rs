//! `dcc_test_start`, `dcc_test_needs_person` and `dcc_test_report`: the
//! agent tests what it did as the person would (`dcc_core::domain::test_run`).
//! Starting asks the person on a card (once per task; always in production)
//! and opens the page in the project's test profile; what only a person can
//! do waits for them; and the report is taken only with what DCC itself saw.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use dcc_core::domain::browser::validate_browser_url;
use dcc_core::domain::project_testing::{ProjectTesting, TestAddress, TestEnvironment};
use dcc_core::domain::session::SessionId;
use dcc_core::domain::test_proof::{TestVideo, TestVideoState};
use dcc_core::domain::test_run::{
    FlowReport, TestDeployState, TestRun, TestRunFlow, TestRunPhase, TestSignIn, MAX_NOTE_CHARS, MAX_RETRIES, MAX_RUN_FLOWS,
};
use dcc_core::ports::{SessionRepo, WorkspaceRepo};
use dcc_tauri::state::SessionCommandState;
use serde::Deserialize;
use serde_json::{json, Value};

use super::test_run_published::{self as published, Step};
use super::{BrowserMcpBridge, TokenBinding, ToolDispatch};
use crate::browser_agent_requests::{BrowserAgentOpenStatus, BrowserAgentRequestScope};
use crate::browser_commands::recording::Recording;
use crate::browser_commands::{revoke_browser_approved_lease, BrowserAuditGrantState};
use crate::test_app::{TestApp, READY_WAIT};
use crate::test_runs::{forget_old_shots, shots_folder, test_runs, LiveRun, TestAnswer};

pub(super) const START: &str = "dcc_test_start";
pub(super) const NEEDS_PERSON: &str = "dcc_test_needs_person";
pub(super) const REPORT: &str = "dcc_test_report";
#[cfg(test)]
pub(super) const NAMES: [&str; 3] = [START, NEEDS_PERSON, REPORT];

/// How long a card waits for the person, within the tool's own time.
const ASK_WAIT: Duration = Duration::from_secs(5 * 60);
/// Asking, having the app up, then opening the page.
const RPC_TIMEOUT: Duration = Duration::from_secs(5 * 60 + 120 + 60);
const MAX_NAME_CHARS: usize = 120;
const MAX_REASON_CHARS: usize = 300;
/// Short enough to be read whole on the card.
const MAX_COMMAND_CHARS: usize = 300;
/// How often DCC looks whether the test's turn is over.
const TURN_LOOK: Duration = Duration::from_secs(10);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartArgs {
    flows: Vec<String>,
    reason: String,
    #[serde(default)]
    environment: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    command: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NeedsArgs {
    test_id: String,
    reason: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReportArgs {
    test_id: String,
    flows: Vec<FlowReport>,
    #[serde(default)]
    not_tested: Vec<String>,
}

enum Call {
    Start(StartArgs),
    NeedsPerson(NeedsArgs),
    Report(ReportArgs),
}

fn short(text: &str, max: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= max && !text.chars().any(char::is_control)
}

/// One line the card shows as it is: nothing hidden, turned around or cut.
fn plain_command(command: &str) -> bool {
    short(command, MAX_COMMAND_CHARS)
        && !command.chars().any(|one| {
            matches!(one, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{feff}'
                | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}')
        })
}

fn parse(name: &str, arguments: Option<&Value>) -> Option<Call> {
    let arguments = arguments?.clone();
    match name {
        START => {
            let args: StartArgs = serde_json::from_value(arguments).ok()?;
            let known = short(&args.reason, MAX_REASON_CHARS)
                && (1..=MAX_RUN_FLOWS).contains(&args.flows.len())
                && args.flows.iter().all(|flow| short(flow, MAX_NAME_CHARS))
                && args
                    .environment
                    .as_deref()
                    .is_none_or(|name| short(name, MAX_NAME_CHARS))
                && args
                    .url
                    .as_deref()
                    .is_none_or(|url| validate_browser_url(url).is_ok())
                && args.command.as_deref().is_none_or(plain_command);
            known.then_some(Call::Start(args))
        }
        NEEDS_PERSON => {
            let args: NeedsArgs = serde_json::from_value(arguments).ok()?;
            short(&args.reason, MAX_REASON_CHARS).then_some(Call::NeedsPerson(args))
        }
        REPORT => {
            let args: ReportArgs = serde_json::from_value(arguments).ok()?;
            ((1..=MAX_RUN_FLOWS).contains(&args.flows.len())
                && args.not_tested.len() <= MAX_RUN_FLOWS)
                .then_some(Call::Report(args))
        }
        _ => None,
    }
}

pub(super) fn is_test_tool(name: &str) -> bool {
    matches!(name, START | NEEDS_PERSON | REPORT)
}

pub(super) fn is_well_formed(name: &str, arguments: Option<&Value>) -> bool {
    parse(name, arguments).is_some()
}

pub(super) fn rpc_timeout(name: &str) -> Option<Duration> {
    matches!(name, START | NEEDS_PERSON).then_some(RPC_TIMEOUT)
}

pub(super) fn definitions() -> [Value; 3] {
    [
        json!({
            "name": START,
            "description": "Start testing, as a person would, what you changed: DCC shows the person a card (it may wait for their OK), opens the page in this project's own test profile of the DCC Browser and answers with the test's id, the steps written for each flow and what must never be done. Use it after a change a person would notice, when the project's own checks pass. flows: only what your change touches, by the names in .devcommandcenter/testing.md when it has them, else a short name in the person's language for what you will try. Local: pass url (http://localhost:PORT, a port free in this task, such as $DCC_PORT) and command, what has your app up on that port; DCC runs it in this task's folder, outside your sandbox, and takes it down when the test ends, so do not start the app yourself. Leave command out only when the app is already up. Published: pass only environment, no url: DCC finds the deploy of this task's commit (or runs the project's command for its address) and waits for it; when it says the deploy is still on its way, call this again with the same arguments. Then act with the dcc_browser_* tools, take a dcc_browser_screenshot where the result of each flow shows, and always end with dcc_test_report.",
            "inputSchema": {"type":"object","additionalProperties":false,"properties":{
                "flows":{"type":"array","minItems":1,"maxItems":MAX_RUN_FLOWS,"items":{"type":"string","minLength":1,"maxLength":MAX_NAME_CHARS}},
                "reason":{"type":"string","minLength":1,"maxLength":MAX_REASON_CHARS,"description":"One sentence for the person, in their language: what you want to see working."},
                "environment":{"type":"string","minLength":1,"maxLength":MAX_NAME_CHARS,"description":"An environment's name in the project's testing file; default: its first one."},
                "url":{"type":"string","minLength":1,"maxLength":2048,"description":"Where to start: the local address your app answers on, or a page of the environment's own site."},
                "command":{"type":"string","minLength":1,"maxLength":MAX_COMMAND_CHARS,"description":"Local only: one line that has the app up on url's port and keeps running, e.g. PORT=4100 yarn dev. The person sees it before agreeing. Not needed when the environment in the testing file has one."}
            },"required":["flows","reason"]},
            "annotations": {"readOnlyHint":false,"destructiveHint":false,"idempotentHint":false,"openWorldHint":true}
        }),
        json!({
            "name": NEEDS_PERSON,
            "description": "During a test, stop at something only the person can do in the DCC Browser: signing in, a code by SMS or e-mail, a CAPTCHA, a passkey. The card asks them; this waits until they say it is done, or stop the test. The test profile keeps the sign-in for the next tests of this project. Never ask for a password or a code in the conversation, and never type one yourself.",
            "inputSchema": {"type":"object","additionalProperties":false,"properties":{
                "testId":{"type":"string","minLength":1,"maxLength":64},
                "reason":{"type":"string","minLength":1,"maxLength":MAX_REASON_CHARS,"description":"What they have to do, in one sentence, in their language."}
            },"required":["testId","reason"]},
            "annotations": {"readOnlyHint":false,"destructiveHint":false,"idempotentHint":false,"openWorldHint":false}
        }),
        json!({
            "name": REPORT,
            "description": "End a test with one result per flow: passed only when you saw it work on the page (DCC refuses it without a page opened and a screenshot taken in this test), failed when it did not, not_tested when you could not try it. In note say what you saw, in the person's language. notTested: what this test leaves out. When something failed, fix it and start again: at most two more times, then tell the person.",
            "inputSchema": {"type":"object","additionalProperties":false,"properties":{
                "testId":{"type":"string","minLength":1,"maxLength":64},
                "flows":{"type":"array","minItems":1,"maxItems":MAX_RUN_FLOWS,"items":{"type":"object","additionalProperties":false,"properties":{
                    "name":{"type":"string","minLength":1,"maxLength":MAX_NAME_CHARS},
                    "status":{"type":"string","enum":["passed","failed","not_tested"]},
                    "note":{"type":"string","minLength":1,"maxLength":MAX_NOTE_CHARS}
                },"required":["name","status","note"]}},
                "notTested":{"type":"array","maxItems":MAX_RUN_FLOWS,"items":{"type":"string","minLength":1,"maxLength":MAX_NOTE_CHARS}}
            },"required":["testId","flows"]},
            "annotations": {"readOnlyHint":false,"destructiveHint":false,"idempotentHint":false,"openWorldHint":false}
        }),
    ]
}

/// Where a session's agent works.
pub(super) struct Place {
    pub checkout: String,
    pub project_root: String,
    pub project_id: String,
    pub workspace_id: String,
}

pub(super) async fn place(
    sessions: &SessionCommandState,
    session_id: &str,
) -> Result<Place, String> {
    let session = SessionRepo::get_session(sessions, &SessionId(session_id.to_string()))
        .await
        .ok()
        .flatten()
        .ok_or_else(|| "This session is not known to DCC.".to_string())?;
    let workspace = dcc_infra::db::SqliteWorkspaceRepo::open(sessions.database_file())
        .map_err(|error| error.to_string())?
        .get_workspace(&session.workspace_id)
        .await
        .ok()
        .flatten()
        .ok_or_else(|| "This session's task is not known to DCC.".to_string())?;
    Ok(Place {
        checkout: crate::diagnostics_tool::working_directory(&session, &workspace),
        project_root: workspace.root_path.trim().to_string(),
        project_id: workspace.project_id.0,
        workspace_id: workspace.id.0,
    })
}

/// Where a test runs.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    environment: String,
    url: String,
    production: bool,
    /// A site the project's file does not name: asked every time.
    unknown: bool,
}

fn is_local(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| match url.host() {
        Some(url::Host::Domain(host)) => host == "localhost" || host.ends_with(".localhost"),
        Some(url::Host::Ipv4(host)) => host.is_loopback(),
        Some(url::Host::Ipv6(host)) => host.is_loopback(),
        None => false,
    })
}

fn same_site(left: &str, right: &str) -> bool {
    match (url::Url::parse(left), url::Url::parse(right)) {
        (Ok(left), Ok(right)) => left.origin() == right.origin(),
        _ => false,
    }
}

fn target(
    testing: &ProjectTesting,
    environment: Option<&str>,
    url: Option<&str>,
) -> Result<Target, String> {
    let known: Option<&TestEnvironment> = match environment {
        Some(name) => match testing.environment(name) {
            Some(known) => Some(known),
            None if testing.environments.is_empty() => None,
            None => {
                let names: Vec<&str> = testing
                    .environments
                    .iter()
                    .map(|environment| environment.name.as_str())
                    .collect();
                return Err(format!(
                    "“{name}” is not an environment of this project; it has: {}",
                    names.join(", ")
                ));
            }
        },
        // A url says which one, before the first of the file.
        None => url
            .and_then(|url| {
                testing
                    .environments
                    .iter()
                    .find(|environment| match &environment.address {
                        TestAddress::Local { .. } => is_local(url),
                        _ => environment.url().is_some_and(|own| same_site(&own, url)),
                    })
            })
            .or_else(|| {
                url.is_none()
                    .then(|| testing.environments.first())
                    .flatten()
            }),
    };
    if let Some(known) = known {
        let named = |url: String| Target {
            environment: known.name.clone(),
            url,
            production: known.production,
            unknown: false,
        };
        return match (&known.address, url) {
            (TestAddress::Local { .. }, Some(url)) if !is_local(url) => Err(format!(
                "“{}” runs on this computer: pass its http://localhost address",
                known.name
            )),
            (TestAddress::Deploy { .. } | TestAddress::Command { .. }, Some(_)) => Err(format!(
                "DCC finds the address of “{}” by itself: leave url out",
                known.name
            )),
            (TestAddress::Deploy { .. } | TestAddress::Command { .. }, None) => {
                Ok(named(String::new()))
            }
            (TestAddress::Url { url: own }, Some(url)) if !same_site(own, url) => Err(format!(
                "that address is not of “{}” ({own})",
                known.name
            )),
            (_, Some(url)) => Ok(named(url.to_string())),
            (_, None) => known
                .url()
                .map(named)
                .ok_or_else(|| "this environment has no address".to_string()),
        };
    }
    let url = url.ok_or_else(|| {
        "pass url, the http://localhost address your app answers on, and command, what has it up there"
            .to_string()
    })?;
    let local = is_local(url);
    let host = url::Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_string))
        .unwrap_or_default();
    Ok(Target {
        environment: if local { "Local".to_string() } else { host },
        url: url.to_string(),
        production: false,
        unknown: !local,
    })
}

/// What DCC runs to have the app up: the agent's command, or the project's
/// own when the test is at the address its file gives and nothing is `up`
/// there.
fn app_command(
    testing: &ProjectTesting,
    target: &Target,
    asked: Option<&str>,
    up: bool,
) -> Result<Option<String>, String> {
    if let Some(command) = asked {
        if !is_local(&target.url) {
            return Err(format!(
                "command is for an app on this computer, and “{}” is not",
                target.environment
            ));
        }
        return Ok(Some(command.trim().to_string()));
    }
    if up {
        return Ok(None);
    }
    Ok(testing
        .environment(&target.environment)
        .filter(|environment| {
            environment
                .url()
                .is_some_and(|own| same_site(&own, &target.url))
        })
        .and_then(|environment| match &environment.address {
            TestAddress::Local { command, .. } => Some(command.trim().to_string()),
            _ => None,
        })
        .filter(|command| plain_command(command)))
}

/// The flows as the project writes them, each only once.
fn flows(testing: &ProjectTesting, asked: &[String]) -> Vec<TestRunFlow> {
    let mut flows: Vec<TestRunFlow> = Vec::new();
    for name in asked {
        let written = testing.flow(name);
        let name = written
            .map(|flow| flow.name.clone())
            .unwrap_or_else(|| name.trim().to_string());
        if flows
            .iter()
            .any(|flow| flow.name.to_lowercase() == name.to_lowercase())
        {
            continue;
        }
        flows.push(TestRunFlow {
            steps: written.map_or(0, |flow| flow.steps.len() as u32),
            name,
            ..Default::default()
        });
    }
    flows
}

/// The accounts DCC signs in with here, as the card names them; with none
/// kept on this computer, the first, whose person signs in on the page.
async fn accounts(testing: &ProjectTesting, project_id: &str) -> (String, TestSignIn) {
    let store = crate::test_account_store::store();
    let mut kept = Vec::new();
    for name in &testing.accounts {
        let account = dcc_infra::test_accounts::load(store.as_ref(), project_id, name).await;
        if matches!(account, Ok(Some(_))) {
            kept.push(name.as_str());
        }
    }
    if kept.is_empty() {
        let first = testing.accounts.first().cloned().unwrap_or_default();
        return (first, TestSignIn::Person);
    }
    (kept.join(", "), TestSignIn::Ready)
}

/// The try this is: failed ones of the same turn count.
fn attempt(before: &[TestRun]) -> Result<u32, String> {
    let failed = before
        .iter()
        .filter(|run| run.phase == TestRunPhase::Failed)
        .count() as u32;
    if failed > MAX_RETRIES {
        return Err(format!(
            "This was already tested {failed} times in this turn and failed. Do not test again: tell the person what still fails and what you tried."
        ));
    }
    Ok(failed + 1)
}

fn plan(
    testing: &ProjectTesting,
    run: &TestRun,
    opened: Result<(), String>,
    about: &str,
) -> String {
    let mut out = format!(
        "Test {} is on, in “{}” ({}).\n",
        run.id, run.environment, run.url
    );
    out.push_str(about);
    match opened {
        Ok(()) => out.push_str("The page is open in the project's test profile and you control it: read dcc_browser_context.\n"),
        Err(error) if !run.command.is_empty() => out.push_str(&format!("The page is not open: {error}\nFix what stops it and call {START} again; if you cannot, report the flows as not_tested and say why.\n")),
        Err(error) => out.push_str(&format!("The page did not open: {error}. Try dcc_browser_open with the same address once; if it still does not, report the flows as not_tested.\n")),
    }
    out.push_str("\nFlows:\n");
    for flow in &run.flows {
        out.push_str(&format!("- {}\n", flow.name));
        let written = testing.flow(&flow.name);
        for (index, step) in written.iter().flat_map(|flow| &flow.steps).enumerate() {
            out.push_str(&format!("  {}. {step}\n", index + 1));
        }
        if written.is_none_or(|flow| flow.steps.is_empty()) {
            out.push_str(
                "  (no written steps: do what a person would do to see your change working)\n",
            );
        }
    }
    if !testing.never.is_empty() {
        out.push_str("\nNever:\n");
        for item in &testing.never {
            out.push_str(&format!("- {item}\n"));
        }
    }
    if run.production {
        out.push_str("\nThis is production, with real data: look only. Create, change, pay, send and delete nothing.\n");
    }
    out.push_str(&if run.sign_in == TestSignIn::Ready {
        format!("\nIf it asks to sign in, open its sign-in form and call dcc_browser_sign_in: DCC signs in with the test account ({}). Call {NEEDS_PERSON} only for what that leaves to the person, such as a CAPTCHA or a code by message.", run.account)
    } else {
        format!("\nIf it asks to sign in, for a code or a CAPTCHA, call {NEEDS_PERSON}: the sign-in stays in this test profile.")
    });
    out.push_str(&format!(
        " Try every step yourself in this test before you call {NEEDS_PERSON}, also one that an earlier test could not do: it may work now."
    ));
    out.push_str(&format!(
        " Take a dcc_browser_screenshot where each flow's result shows. End with {REPORT}, testId {}.",
        run.id
    ));
    out
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// The engine of the page: a test in it is not a test in every browser.
fn engine() -> &'static str {
    if crate::browser_lend::place::hosts_pages() {
        "Chrome"
    } else if cfg!(windows) {
        "Edge WebView2"
    } else {
        "WebKit"
    }
}

pub(super) fn said(text: String) -> ToolDispatch {
    ToolDispatch::executed(
        json!({"content":[{"type":"text","text":text}]}),
        BrowserAuditGrantState::NotApplicable,
    )
}

pub(super) const STOPPED: &str = "The person stopped this test. Do not go on testing: say what was left untested.";
pub(super) const GONE: &str = "This test is no longer going on (stopped, finished or replaced by another). Start another with dcc_test_start if it is still needed.";

pub(super) async fn run(
    bridge: &BrowserMcpBridge,
    binding: &TokenBinding,
    name: &str,
    arguments: Option<Value>,
) -> ToolDispatch {
    let Some(call) = parse(name, arguments.as_ref()) else {
        return ToolDispatch::rejected();
    };
    if !bridge.lease_is_current(binding) {
        return ToolDispatch::rejected();
    }
    let result = match call {
        Call::Start(args) => start(bridge, binding, args).await,
        Call::NeedsPerson(args) => needs_person(bridge, binding, args).await,
        Call::Report(args) => report(bridge, binding, args).await,
    };
    match result {
        Ok(text) => said(text),
        Err(error) => ToolDispatch::computer_error(&error),
    }
}

/// Keeps the test as it is now in the session.
pub(super) async fn record(sessions: &SessionCommandState, live: &LiveRun) -> Result<(), String> {
    sessions
        .record_test_run(
            &SessionId(live.session_id.clone()),
            &live.turn_id,
            live.run.clone(),
        )
        .await
        .map_err(|error| format!("the test could not be recorded: {error}"))
}

/// Ends a test with `phase`, records it and takes the Browser back.
pub(crate) async fn close(sessions: &SessionCommandState, mut live: LiveRun, phase: TestRunPhase) {
    live.run.phase = phase;
    live.run.needs = String::new();
    live.run.ended_at = Some(now());
    // Not wanting a test takes nothing back; stopping one does.
    if phase == TestRunPhase::Stopped {
        (live.stop)();
    }
    if let Err(error) = record(sessions, &live).await {
        eprintln!("[DCC] {error}");
    }
}

/// The client went away while a card waited: the test does not stay open.
struct Waiting<'a> {
    sessions: &'a SessionCommandState,
    id: &'a str,
    answered: bool,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        if self.answered {
            return;
        }
        if let Some(live) = test_runs().end(self.id) {
            let sessions = self.sessions.clone();
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                runtime
                    .spawn(async move { close(&sessions, live, TestRunPhase::Stopped).await });
            }
        }
    }
}

/// The person's answer to the card, none when they did not give one in time.
async fn ask(sessions: &SessionCommandState, id: &str) -> Option<TestAnswer> {
    let answer = test_runs().wait(id);
    let mut waiting = Waiting {
        sessions,
        id,
        answered: false,
    };
    let answer = tokio::time::timeout(ASK_WAIT, answer).await;
    waiting.answered = true;
    match answer {
        Ok(Ok(answer)) => Some(answer),
        // Its card was replaced or stopped: nothing is left to answer.
        Ok(Err(_)) => Some(TestAnswer::Stop),
        Err(_) => None,
    }
}

/// Whether something is up on `url`. The app of a try before this one may
/// still be closing, so it is looked at up to `looks` times.
async fn still_answers(url: &str, looks: u32) -> bool {
    for look in 0..looks {
        if look > 0 {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let url = url.to_string();
        if !tokio::task::spawn_blocking(move || crate::test_app::answers(&url))
            .await
            .unwrap_or(false)
        {
            return false;
        }
    }
    true
}

/// The task's own variables, for a command of its project.
pub(super) async fn run_env(sessions: &SessionCommandState, place: &Place) -> Vec<(String, String)> {
    match dcc_infra::db::SqliteWorkspaceRepo::open(sessions.database_file()) {
        Ok(repo) => {
            dcc_infra::workspace_env::workspace_run_env_at(
                &repo,
                &place.workspace_id,
                &place.checkout,
            )
            .await
        }
        Err(_) => Vec::new(),
    }
}

/// Runs `command` for the test `id` until `url` answers.
async fn have_app_up(
    sessions: &SessionCommandState,
    place: &Place,
    id: &str,
    command: &str,
    url: &str,
) -> Result<(), String> {
    if still_answers(url, 20).await {
        return Err(format!(
            "something else already answers on {url}, so your command was not run: use another port, or leave command out when that is your app"
        ));
    }
    let env = run_env(sessions, place).await;
    let app = Arc::new(TestApp::start(command, &place.checkout, &env)?);
    let running = || test_runs().is_live(id);
    app.ready(url, READY_WAIT, running).await?;
    // Stopped in the meantime: it goes down here.
    test_runs()
        .change(id, |live| live.app = Some(app))
        .map(|_| ())
        .ok_or_else(|| STOPPED.to_string())
}

/// A turn that ended with no report leaves nothing going on: neither the
/// app nor the test profile.
fn end_with_turn(sessions: &SessionCommandState, live: &LiveRun) {
    let sessions = sessions.clone();
    let (id, turn) = (live.run.id.clone(), live.turn_id.clone());
    let session = SessionId(live.session_id.clone());
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(TURN_LOOK).await;
            if !test_runs().is_live(&id) {
                return;
            }
            if let Ok(Some(now)) = sessions.testing_turn(&session).await {
                if now.over || now.turn_id != turn {
                    test_runs().end(&id);
                    return;
                }
            }
        }
    });
}

async fn start(
    bridge: &BrowserMcpBridge,
    binding: &TokenBinding,
    args: StartArgs,
) -> Result<String, String> {
    let sessions = &bridge.sessions;
    // Left over: opening the page, and seeing where it goes.
    let ends = tokio::time::Instant::now() + RPC_TIMEOUT - Duration::from_secs(120);
    let place = place(sessions, &binding.session_id).await?;
    let (checkout, root) = (place.checkout.clone(), place.project_root.clone());
    let shots = shots_folder(sessions.database_file());
    let (testing, commit, head) = tokio::task::spawn_blocking(move || {
        forget_old_shots(&shots, std::time::SystemTime::now());
        let source = dcc_infra::project_testing::testing_source(&checkout, &root);
        let testing = dcc_infra::project_testing::load_testing(source);
        let commit = dcc_infra::project_testing::checkout_commit(&checkout);
        let head = dcc_infra::project_testing::checkout_head(&checkout);
        (testing, commit, head)
    })
    .await
    .map_err(|error| error.to_string())?;
    let target = target(&testing, args.environment.as_deref(), args.url.as_deref())?;
    let turn = sessions
        .testing_turn(&SessionId(binding.session_id.clone()))
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "a test belongs to a turn, and none is running".to_string())?;
    // The one that waits for its deploy goes on; the person already agreed.
    let waiting = test_runs().in_session(&binding.session_id).filter(|live| {
        live.run.deploy.state == TestDeployState::Waiting
            && live.turn_id == turn.turn_id
            && live.run.environment == target.environment
            && live.run.commit == commit
    });
    let attempt = attempt(&turn.runs)?;
    let environment = testing
        .environment(&target.environment)
        .filter(|_| !target.unknown)
        .cloned();
    let looked_for = published::is_looked_for(environment.as_ref());
    if waiting.is_none() {
        published::check(sessions, &place, environment.as_ref(), &head).await?;
    }
    let kept = published::kept(&place.project_id, environment.as_ref()).await;
    // An address the agent gave may be of an app the person has up.
    let up = args.command.is_none()
        && args.url.is_some()
        && is_local(&target.url)
        && still_answers(&target.url, 4).await;
    let command = match app_command(&testing, &target, args.command.as_deref(), up)? {
        None => published::command(environment.as_ref()),
        app => app,
    };
    if command.as_deref().is_some_and(|command| !plain_command(command)) {
        return Err("the environment's command cannot be shown whole on the card: the person shortens it in DCC › Skills › Tests".to_string());
    }
    if turn.read_only && command.is_some() {
        return Err("this turn is read-only, so DCC runs no command in it: test an app that is already up, or say it was not tested".to_string());
    }
    let unseen = command
        .as_deref()
        .is_some_and(|command| !test_runs().allowed_command(&binding.session_id, command, &target.url));
    let asks = waiting.is_none()
        && (target.production
            || target.unknown
            || (unseen && !turn.full_access)
            || !(turn.full_access || test_runs().allowed(&binding.session_id)));
    let (account, sign_in) = accounts(&testing, &place.project_id).await;
    let id = match &waiting {
        Some(live) => live.run.id.clone(),
        None => format!("test-{}", uuid::Uuid::new_v4().simple()),
    };
    let live = LiveRun {
        session_id: binding.session_id.clone(),
        turn_id: turn.turn_id,
        project_id: place.project_id.clone(),
        run: TestRun {
            id: id.clone(),
            phase: if asks {
                TestRunPhase::Asking
            } else {
                TestRunPhase::Running
            },
            environment: target.environment,
            url: target.url.clone(),
            command: command.clone().unwrap_or_default(),
            production: target.production,
            unasked: kept.unasked(),
            account,
            sign_in,
            flows: flows(&testing, &args.flows),
            commit,
            local_changes: is_local(&target.url) && head.changed > 0,
            browser: engine().to_string(),
            attempt,
            started_at: now(),
            ..Default::default()
        },
        opened: false,
        stop: {
            let page = bridge
                .browser
                .page(&binding.workspace_id, Some(&binding.session_id));
            let requests = bridge.browser_requests.clone();
            let (session, lease) = (binding.session_id.clone(), binding.lease_id.clone());
            Arc::new(move || {
                revoke_browser_approved_lease(&page, &lease);
                requests.forget_task_approval(&session);
            })
        },
        app: None,
        recording: None,
        refused: Vec::new(),
        taken_over: false,
        deploy_origins: Vec::new(),
        origins: Vec::new(),
        waiting_since: None,
    };
    if waiting.is_none() {
        if let Some(before) = test_runs().begin(live.clone()) {
            close(sessions, before, TestRunPhase::Stopped).await;
        }
        end_with_turn(sessions, &live);
        if let Err(error) = record(sessions, &live).await {
            test_runs().end(&id);
            return Err(error);
        }
    }
    if asks {
        match ask(sessions, &id).await {
            Some(TestAnswer::Start | TestAnswer::Done) => {}
            answer => {
                let phase = match answer {
                    Some(TestAnswer::Decline) => TestRunPhase::Declined,
                    _ => TestRunPhase::Stopped,
                };
                if let Some(live) = test_runs().end(&id) {
                    close(sessions, live, phase).await;
                }
                return Err(match answer {
                    Some(TestAnswer::Decline) => "The person does not want this tested now. Do not ask again in this turn: finish, and say it was not tested.".to_string(),
                    Some(_) => STOPPED.to_string(),
                    None => "The person did not answer. Finish, and say it was not tested.".to_string(),
                });
            }
        }
        let live = test_runs()
            .change(&id, |live| live.run.phase = TestRunPhase::Running)
            .ok_or_else(|| STOPPED.to_string())?;
        record(sessions, &live).await?;
    }
    let about = environment
        .as_ref()
        .map(|environment| published::about(environment, &head, kept.unasked()))
        .unwrap_or_default();
    let url = match environment.as_ref().filter(|_| looked_for) {
        None => target.url,
        Some(environment) => {
            match published::address(sessions, &place, &id, environment, &head, ends).await? {
                Step::At(url) => url,
                Step::Later(told) => return Ok(told),
                Step::Broken(error) => {
                    let live = test_runs().change(&id, |_| {}).ok_or_else(|| STOPPED.to_string())?;
                    return Ok(plan(&testing, &live.run, Err(error), &about));
                }
            }
        }
    };
    if let Some(command) = command.as_ref().filter(|_| !looked_for) {
        let up = have_app_up(sessions, &place, &id, command, &url).await;
        if test_runs().of(&id, &binding.session_id).is_none() {
            return Err(STOPPED.to_string());
        }
        if let Err(error) = up {
            let live = test_runs().change(&id, |_| {}).ok_or_else(|| STOPPED.to_string())?;
            return Ok(plan(&testing, &live.run, Err(error), &about));
        }
    }
    let result = bridge
        .browser_requests
        .request_open_with(
            BrowserAgentRequestScope {
                workspace_id: binding.workspace_id.clone(),
                session_id: binding.session_id.clone(),
                provider_id: binding.provider_id.clone(),
                lease_id: binding.lease_id.clone(),
            },
            url.clone(),
            args.reason,
            true,
            Some(place.project_id),
        )
        .await;
    let opened = match result.status {
        BrowserAgentOpenStatus::Approved => Ok(()),
        _ => Err(result
            .message
            .unwrap_or_else(|| "it was not allowed or took too long".to_string())),
    };
    let live = test_runs()
        .change(&id, |live| live.opened = opened.is_ok())
        .ok_or_else(|| STOPPED.to_string())?;
    let mut about = about;
    if let Some(environment) = environment
        .as_ref()
        .filter(|environment| {
            opened.is_ok()
                && !environment.production
                && !matches!(environment.address, TestAddress::Local { .. })
        })
    {
        about.push_str(
            &published::arrive(bridge, binding, &id, &testing, environment, &kept, &url).await,
        );
    }
    if opened.is_ok() {
        record_video(bridge, binding, &id).await;
    }
    Ok(plan(&testing, &live.run, opened, &about))
}

/// The page is recorded from here to the report, where DCC records.
async fn record_video(bridge: &BrowserMcpBridge, binding: &TokenBinding, id: &str) {
    let page = bridge
        .browser
        .page(&binding.workspace_id, Some(&binding.session_id));
    let (task, session) = (&binding.workspace_id, &binding.session_id);
    let started = Recording::start(&page, &bridge.sessions, task, session, id).await;
    test_runs().change(id, |live| match started {
        Ok(recording) => live.recording = recording.map(Arc::new),
        Err(error) => {
            eprintln!("[DCC] the test is not recorded: {error}");
            live.run.video.state = TestVideoState::Failed;
        }
    });
}

async fn needs_person(
    bridge: &BrowserMcpBridge,
    binding: &TokenBinding,
    args: NeedsArgs,
) -> Result<String, String> {
    let sessions = &bridge.sessions;
    let id = args.test_id.as_str();
    let live = test_runs()
        .of(id, &binding.session_id)
        .ok_or_else(|| GONE.to_string())?;
    if live.run.phase != TestRunPhase::Running {
        return Err("this test is already waiting for the person".to_string());
    }
    let live = test_runs()
        .change(id, |live| {
            live.run.phase = TestRunPhase::NeedsPerson;
            live.run.needs = args.reason.trim().to_string();
        })
        .ok_or_else(|| GONE.to_string())?;
    // What the person does on the page is theirs.
    if let Some(recording) = &live.recording {
        recording.hold(true);
    }
    record(sessions, &live).await?;
    let answer = ask(sessions, id).await;
    if matches!(answer, Some(TestAnswer::Stop | TestAnswer::Decline)) {
        if let Some(live) = test_runs().end(id) {
            close(sessions, live, TestRunPhase::Stopped).await;
        }
        return Err(STOPPED.to_string());
    }
    let live = test_runs()
        .change(id, |live| {
            live.run.phase = TestRunPhase::Running;
            live.run.needs = String::new();
        })
        .ok_or_else(|| STOPPED.to_string())?;
    if let Some(recording) = live.recording.as_ref().filter(|_| answer.is_some()) {
        recording.hold(false);
    }
    record(sessions, &live).await?;
    Ok(match answer {
        Some(_) => "The person says it is done. Read dcc_browser_context and go on; if the page still asks for it, say so.".to_string(),
        None => format!("The person has not answered. End with {REPORT}: what depended on it is not_tested, and the note says what is missing."),
    })
}

async fn report(
    bridge: &BrowserMcpBridge,
    binding: &TokenBinding,
    args: ReportArgs,
) -> Result<String, String> {
    let id = args.test_id.as_str();
    let mut live = test_runs()
        .of(id, &binding.session_id)
        .ok_or_else(|| GONE.to_string())?;
    if live.run.phase != TestRunPhase::Running {
        return Err("this test waits for the person; report after they answer".to_string());
    }
    // The page may have come up later, by `dcc_browser_open`: a picture
    // taken in this test is of an open page.
    let opened = live.opened || live.run.shots > 0;
    let shots = live.run.shots;
    live.run.accept(&args.flows, &args.not_tested, opened, shots)?;
    live.run.ended_at = Some(now());
    if let Some(recording) = live.recording.take() {
        live.run.video = match recording.finish().await {
            Ok(seconds) => TestVideo {
                state: TestVideoState::Kept,
                seconds,
            },
            Err(error) => {
                eprintln!("[DCC] the test's video was not kept: {error}");
                TestVideo {
                    state: TestVideoState::Failed,
                    seconds: 0,
                }
            }
        };
    }
    record(&bridge.sessions, &live).await?;
    test_runs().end(id);
    let left = (MAX_RETRIES + 1).saturating_sub(live.run.attempt);
    Ok(match live.run.phase {
        TestRunPhase::Failed if left > 0 => format!(
            "Recorded: it failed. The person sees the card. Fix the cause when it is in your change and test again ({left} more at most); otherwise tell them what fails."
        ),
        TestRunPhase::Failed => "Recorded: it failed again. Do not test any more in this turn: tell the person what still fails and what you tried.".to_string(),
        TestRunPhase::Blocked => "Recorded: part of it could not be tested. The person sees the card; say plainly what is left untested.".to_string(),
        _ => "Recorded: it passed. The person sees the card with the pictures; do not repeat it all in your answer.".to_string(),
    })
}

/// "Parar" with nothing waiting: the test ends where it is.
pub(crate) async fn stop(sessions: &SessionCommandState, live: LiveRun) {
    close(sessions, live, TestRunPhase::Stopped).await;
}

/// A picture the agent took during a test is kept for its card.
pub(super) fn keep_shot(sessions: &SessionCommandState, session_id: &str, png: &[u8]) {
    let folder = shots_folder(Path::new(sessions.database_file()));
    test_runs().keep_shot(session_id, &folder, png);
}

#[cfg(test)]
#[path = "test_run_tools_tests.rs"]
mod tests;
