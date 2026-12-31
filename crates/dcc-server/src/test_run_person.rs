//! `dcc_test_needs_person`: the test stops at what only the person can do.
//! When the page asks for a code, its card takes one, here or on the phone,
//! and DCC types it (`message_code`); the rest they do on the page. The
//! recording holds the whole time.

use std::time::Duration;

use dcc_core::domain::test_run::{TestCode, TestRunPhase};
use dcc_infra::test_accounts;
use tokio::time::Instant;

use super::test_run_tools::{ask, close, place, record, ASK_WAIT, GONE, REPORT, STOPPED};
use super::{BrowserMcpBridge, TokenBinding};
use crate::browser_commands::sign_in::message_code::{asks_for_code, type_code, CodeEnd};
use crate::test_runs::{test_runs, LiveRun, TestAnswer};

/// After a code the page did not take, at least this long for another.
const ANOTHER_CODE: Duration = Duration::from_secs(90);
/// With the page open on the phone, the wait goes on by this much at a time.
const STILL_AT_IT: Duration = Duration::from_secs(20);
/// Never past what the tool itself may take, typing included.
const LONGEST: Duration = Duration::from_secs(6 * 60 + 30);

/// The addresses a code may be typed at: where the test is, and those of
/// the project's test accounts.
struct Sites {
    own: Vec<String>,
    accounts: Vec<test_accounts::TestAccount>,
    running: Option<String>,
}

fn origin(url: &str) -> Option<String> {
    let url = url::Url::parse(url).ok()?;
    url.has_host().then(|| url.origin().ascii_serialization())
}

impl Sites {
    async fn of(bridge: &BrowserMcpBridge, live: &LiveRun) -> Self {
        let mut own: Vec<String> = origin(&live.run.url).into_iter().collect();
        own.extend(live.origins.iter().chain(&live.deploy_origins).cloned());
        let mut accounts = Vec::new();
        if let Ok(place) = place(&bridge.sessions, &live.session_id).await {
            let (checkout, root) = (place.checkout, place.project_root);
            let testing = tokio::task::spawn_blocking(move || {
                dcc_infra::project_testing::load_testing(
                    dcc_infra::project_testing::testing_source(&checkout, &root),
                )
            })
            .await
            .unwrap_or_default();
            let store = crate::test_account_store::store();
            for name in &testing.accounts {
                let kept = test_accounts::load(store.as_ref(), &place.project_id, name).await;
                accounts.extend(kept.ok().flatten());
            }
        }
        Self {
            running: live.app.is_some().then(|| origin(&live.run.url)).flatten(),
            own,
            accounts,
        }
    }

    fn enters(&self, origin: &str) -> bool {
        self.own.iter().any(|own| own == origin)
            || self
                .accounts
                .iter()
                .any(|account| account.enters(origin, self.running.as_deref()))
    }
}

/// Whether the phone can show the page: only one in this machine's own
/// browser (`test_page`); on the Mac the person has it in front of them.
async fn on_phone(_task: &str, _session: &str) -> bool {
    #[cfg(unix)]
    return crate::test_page::can_show(_task, _session).await;
    #[cfg(not(unix))]
    false
}

async fn seen(_id: &str) -> bool {
    #[cfg(unix)]
    return crate::test_page::is_seen(_id).await;
    #[cfg(not(unix))]
    false
}

async fn off_phone(_id: &str) {
    #[cfg(unix)]
    crate::test_page::leave(_id).await;
}

pub(super) async fn needs_person(
    bridge: &BrowserMcpBridge,
    binding: &TokenBinding,
    id: &str,
    reason: &str,
) -> Result<String, String> {
    let sessions = &bridge.sessions;
    let live = test_runs()
        .of(id, &binding.session_id)
        .ok_or_else(|| GONE.to_string())?;
    if live.run.phase != TestRunPhase::Running {
        return Err("this test is already waiting for the person".to_string());
    }
    // What the person does on the page is theirs.
    if let Some(recording) = &live.recording {
        recording.hold(true);
    }
    let page = bridge
        .browser
        .page(&binding.workspace_id, Some(&binding.session_id));
    let (task, session) = (&binding.workspace_id, &binding.session_id);
    let sites = Sites::of(bridge, &live).await;
    let on_phone = on_phone(task, session).await;
    let asks = asks_for_code(&page, sessions, task, session, |at| sites.enters(at)).await;
    let live = test_runs()
        .change(id, |live| {
            live.run.phase = TestRunPhase::NeedsPerson;
            live.run.needs = reason.trim().to_string();
            live.run.stops += 1;
            live.run.code = if asks { TestCode::Asked } else { TestCode::None };
            live.run.phone_page = on_phone;
        })
        .ok_or_else(|| GONE.to_string())?;
    record(sessions, &live).await?;

    let code_is = |code| test_runs().change(id, |live| live.run.code = code);
    let started = Instant::now();
    let mut until = started + ASK_WAIT;
    let mut typed = false;
    let answer = loop {
        let left = until.saturating_duration_since(Instant::now());
        let answer = ask(sessions, id, left).await;
        // They are at it, on the phone.
        if answer.is_none() && Instant::now() < started + LONGEST && seen(id).await {
            until = (Instant::now() + STILL_AT_IT).min(started + LONGEST);
            continue;
        }
        if answer != Some(TestAnswer::Code) {
            break answer;
        }
        let Some(code) = test_runs().take_code(id) else {
            continue;
        };
        let live = code_is(TestCode::Typing).ok_or(STOPPED)?;
        record(sessions, &live).await?;
        let stopped = || !test_runs().is_live(id);
        let enters = |at: &str| sites.enters(at);
        let end = type_code(&page, sessions, task, session, code, enters, stopped).await;
        let next = match end {
            Ok(CodeEnd::Taken) => {
                typed = true;
                break Some(TestAnswer::Code);
            }
            Ok(CodeEnd::Stopped) => return Err(STOPPED.to_string()),
            Ok(CodeEnd::Refused) => TestCode::Refused,
            // It is for them to do on the page now.
            Ok(CodeEnd::NotAsked) | Err(_) => TestCode::None,
        };
        let live = code_is(next).ok_or(STOPPED)?;
        record(sessions, &live).await?;
        until = until.max(Instant::now() + ANOTHER_CODE).min(started + LONGEST);
    };
    if matches!(answer, Some(TestAnswer::Stop | TestAnswer::Decline)) {
        let ended = test_runs().end(id);
        off_phone(id).await;
        if let Some(live) = ended {
            close(sessions, live, TestRunPhase::Stopped).await;
        }
        return Err(STOPPED.to_string());
    }
    let next = test_runs().change(id, |live| {
        live.run.phase = TestRunPhase::Running;
        live.run.needs = String::new();
        live.run.code = TestCode::None;
        live.run.phone_page = false;
    });
    // Only now that it no longer waits, or the phone would open it again: the
    // page has its own size back before the agent, or the video, goes on.
    off_phone(id).await;
    let live = next.ok_or_else(|| STOPPED.to_string())?;
    if let Some(recording) = live.recording.as_ref().filter(|_| answer.is_some()) {
        recording.hold(false);
    }
    record(sessions, &live).await?;
    Ok(match answer {
        Some(_) if typed => "The person gave the code, DCC typed it and the page took it. Read dcc_browser_context and go on.".to_string(),
        Some(_) => "The person says it is done. Read dcc_browser_context and go on; if the page still asks for it, say so.".to_string(),
        None => format!("The person has not answered. End with {REPORT}: what depended on it is not_tested, and the note says what is missing."),
    })
}
