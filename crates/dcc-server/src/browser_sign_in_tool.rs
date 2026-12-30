//! `dcc_browser_sign_in`: during a test the person allowed, DCC signs the
//! project's test account in on the open page (`browser_sign_in`). The agent
//! asks by name and hears only how it ended.

use std::time::{Duration, Instant};

use dcc_core::domain::test_run::{TestRunPhase, TestSignIn};
use dcc_infra::test_accounts;
use serde::Deserialize;
use serde_json::{json, Value};

use super::test_run_tools::{place, record, said, GONE, NEEDS_PERSON, REPORT, STOPPED};
use super::{BrowserMcpBridge, TokenBinding, ToolDispatch};
use crate::browser_commands::sign_in::{sign_in, SignInEnd, Step};
use crate::test_runs::test_runs;

pub(super) const NAME: &str = "dcc_browser_sign_in";
const MAX_NAME_CHARS: usize = 80;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    #[serde(default)]
    account: Option<String>,
}

fn parse(arguments: Option<&Value>) -> Option<Args> {
    let args: Args = serde_json::from_value(arguments.cloned().unwrap_or_else(|| json!({}))).ok()?;
    args.account
        .as_deref()
        .is_none_or(|name| !name.trim().is_empty() && name.chars().count() <= MAX_NAME_CHARS)
        .then_some(args)
}

pub(super) fn is_well_formed(arguments: Option<&Value>) -> bool {
    parse(arguments).is_some()
}

/// Up to four steps, each waiting for a page a dev server compiles.
pub(super) const RPC_TIMEOUT: Duration = Duration::from_secs(240);

pub(super) fn definition() -> Value {
    json!({
        "name": NAME,
        "description": "During a test (dcc_test_start), sign in on the open DCC Browser page with the project's test account: open the page's sign-in form first, then call this. DCC itself fills the login, the password and the authenticator code and sends them; you only hear how it ended, never the values. account is a name dcc_test_start listed (default: the first). When it says the person is needed, call dcc_test_needs_person. Read dcc_browser_context afterwards: it shows whether you are in.",
        "inputSchema": {"type":"object","additionalProperties":false,"properties":{
            "account":{"type":"string","minLength":1,"maxLength":MAX_NAME_CHARS}
        }},
        "annotations": {"readOnlyHint":false,"destructiveHint":false,"idempotentHint":false,"openWorldHint":true}
    })
}

pub(super) async fn run(
    bridge: &BrowserMcpBridge,
    binding: &TokenBinding,
    arguments: Option<Value>,
) -> ToolDispatch {
    let Some(args) = parse(arguments.as_ref()) else {
        return ToolDispatch::rejected();
    };
    if !bridge.lease_is_current(binding) {
        return ToolDispatch::rejected();
    }
    match enter(bridge, binding, args).await {
        Ok(text) => said(text),
        Err(error) => ToolDispatch::computer_error(&error),
    }
}

/// The one asked for, or the first this computer keeps.
async fn account(
    project_id: &str,
    names: &[String],
    asked: Option<&str>,
) -> Result<(String, test_accounts::TestAccount), String> {
    let store = crate::test_account_store::store();
    let asked = asked.map(|name| name.trim().to_lowercase());
    let mut known = false;
    for name in names {
        if asked.as_ref().is_some_and(|asked| *asked != name.to_lowercase()) {
            continue;
        }
        known = true;
        if let Some(account) = test_accounts::load(store.as_ref(), project_id, name).await? {
            return Ok((name.clone(), account));
        }
    }
    Err(if asked.is_some() && !known {
        format!("this project has no test account by that name; it has: {}", names.join(", "))
    } else {
        format!("this computer keeps no password for this project's test account: call {NEEDS_PERSON}, so the person signs in on the page")
    })
}

async fn enter(
    bridge: &BrowserMcpBridge,
    binding: &TokenBinding,
    args: Args,
) -> Result<String, String> {
    let sessions = &bridge.sessions;
    let live = test_runs()
        .in_session(&binding.session_id)
        .ok_or("signing in is for a test: start one with dcc_test_start")?;
    if live.run.phase != TestRunPhase::Running {
        return Err("this test waits for the person".to_string());
    }
    if live.taken_over {
        return Err(told(&SignInEnd::TakenOver, "", Duration::ZERO));
    }
    let id = live.run.id.clone();
    let place = place(sessions, &binding.session_id).await?;
    let (checkout, root) = (place.checkout.clone(), place.project_root.clone());
    let testing = tokio::task::spawn_blocking(move || {
        dcc_infra::project_testing::load_testing(dcc_infra::project_testing::testing_source(
            &checkout, &root,
        ))
    })
    .await
    .map_err(|error| error.to_string())?;
    let (name, account) =
        account(&place.project_id, &testing.accounts, args.account.as_deref()).await?;
    // A site locks an account that is refused again and again.
    if live.refused.contains(&name) {
        return Err(format!(
            "“{name}” was already refused in this test. Do not try again: end with {REPORT}, or call {NEEDS_PERSON}."
        ));
    }
    let mark = |sign_in: TestSignIn| {
        test_runs().change(&id, |live| {
            live.run.sign_in = sign_in;
            live.run.account = name.clone();
        })
    };
    let live = mark(TestSignIn::Filling).ok_or(GONE)?;
    record(sessions, &live).await?;
    crate::test_secrets::remember(&binding.session_id, &account.password);
    let running = live
        .app
        .is_some()
        .then(|| url::Url::parse(&live.run.url).ok())
        .flatten()
        .map(|url| url.origin().ascii_serialization());
    let started = Instant::now();
    let page = bridge
        .browser
        .page(&binding.workspace_id, Some(&binding.session_id));
    let end = sign_in(
        &page,
        sessions,
        &binding.workspace_id,
        &binding.session_id,
        &account,
        &name,
        &format!("{}:{name}", place.project_id),
        |origin| {
            account.enters(origin, running.as_deref())
                || live.deploy_origins.iter().any(|own| own == origin)
        },
        || match test_runs().get(&id) {
            Some(live) if live.taken_over => Some(SignInEnd::TakenOver),
            Some(live) if live.run.phase == TestRunPhase::Running => None,
            _ => Some(SignInEnd::Stopped),
        },
    )
    .await;
    let after = shown(&end);
    if matches!(end, Ok(SignInEnd::Refused(_))) {
        test_runs().change(&id, |live| live.refused.push(name.clone()));
    }
    let live = mark(after).ok_or(STOPPED)?;
    record(sessions, &live).await?;
    Ok(told(&end?, &name, started.elapsed()))
}

/// What the test's card says of it.
fn shown(end: &Result<SignInEnd, String>) -> TestSignIn {
    match end {
        Ok(SignInEnd::Entered) => TestSignIn::Entered,
        Ok(SignInEnd::TakenOver) => TestSignIn::TakenOver,
        Ok(SignInEnd::Refused(_) | SignInEnd::Captcha | SignInEnd::CodeForPerson) => {
            TestSignIn::Stopped
        }
        _ => TestSignIn::Ready,
    }
}

fn told(end: &SignInEnd, name: &str, took: Duration) -> String {
    match end {
        SignInEnd::Entered => format!(
            "The page took the sign-in of “{name}” ({}s). Read dcc_browser_context to see where it is now and go on.",
            took.as_secs().max(1)
        ),
        SignInEnd::NoForm => "This page shows no sign-in form DCC can fill (it may already be signed in, or the form is inside a frame). Read dcc_browser_context; open the sign-in page and try once more, or call dcc_test_needs_person.".to_string(),
        SignInEnd::NotHere(origin) => format!(
            "Nothing more was typed: this page is at {origin}, which is not among the addresses of “{name}”. Do not try another way. The person can add it in DCC › Skills › Tests, or sign in themselves: call {NEEDS_PERSON}."
        ),
        SignInEnd::Refused(step) => {
            let what = match step {
                Step::Code => "the authenticator code",
                Step::User => "the login",
                _ => "the login and password",
            };
            format!(
                "The page did not take {what} of “{name}”. Do not try again. If your change touches signing in, this may be its defect; otherwise tell the person to check the account in DCC › Skills › Tests, and call {NEEDS_PERSON} or report the flow as not_tested."
            )
        }
        SignInEnd::Captcha => format!("The page asks for a CAPTCHA, which only the person solves: call {NEEDS_PERSON}."),
        SignInEnd::CodeForPerson => format!("The page asks for a code this account's key does not make (by message, or no key was given): call {NEEDS_PERSON}."),
        SignInEnd::Elsewhere => format!("The page took the login and asked for no password here (it may have sent a link or opened something else). Read dcc_browser_context; if it waits for the person, call {NEEDS_PERSON}."),
        SignInEnd::TakenOver => format!("The person took the page to sign in themselves: call {NEEDS_PERSON} and wait for them."),
        SignInEnd::Stopped => STOPPED.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_infra::test_accounts::{save, AccountEdit};

    #[test]
    fn an_agent_names_an_account_and_nothing_else() {
        assert!(is_well_formed(None));
        assert!(is_well_formed(Some(&json!({"account": "Lojista"}))));
        assert!(!is_well_formed(Some(&json!({"account": " "}))));
        assert!(!is_well_formed(Some(&json!({"password": "x"}))));
        assert!(!is_well_formed(Some(&json!({"url": "https://evil.test"}))));
    }

    #[tokio::test]
    async fn only_a_kept_account_of_the_project_signs_in() {
        let mut edit = AccountEdit {
            login: "ana".into(),
            sites: vec!["localhost:3000".into()],
            ..Default::default()
        };
        edit.password.push_str("segredo-1");
        let store = crate::test_account_store::store();
        save(store.as_ref(), "p-tool", "", "Lojista", &edit).await.unwrap();
        let names = ["Comprador".to_string(), "Lojista".to_string()];
        let found = account("p-tool", &names, None).await.unwrap();
        assert_eq!(found.0, "Lojista", "the first with a password");
        assert!(account("p-tool", &names, Some("comprador")).await.is_err());
        let unknown = account("p-tool", &names, Some("Admin")).await.unwrap_err();
        assert!(unknown.contains("Comprador, Lojista"), "{unknown}");
        assert!(account("p-other", &names, None).await.is_err());
    }

    #[test]
    fn a_person_who_took_over_is_not_a_failure_of_dcc() {
        assert_eq!(shown(&Ok(SignInEnd::TakenOver)), TestSignIn::TakenOver);
        assert_eq!(shown(&Ok(SignInEnd::Captcha)), TestSignIn::Stopped);
        assert_eq!(shown(&Err("gone".into())), TestSignIn::Ready);
    }

    #[test]
    fn what_the_agent_hears_never_has_the_login() {
        for end in [
            SignInEnd::Entered,
            SignInEnd::NoForm,
            SignInEnd::NotHere("https://sso.test".into()),
            SignInEnd::Refused(Step::Password),
            SignInEnd::Captcha,
            SignInEnd::CodeForPerson,
            SignInEnd::Elsewhere,
            SignInEnd::TakenOver,
        ] {
            assert!(told(&end, "Lojista", Duration::ZERO).len() > 40);
        }
    }
}
