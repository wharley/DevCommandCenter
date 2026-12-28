//! "Contas de código" against a fake desktop and machine: the cards per
//! host, signing in by code and by token, leaving an account, and taking
//! this Mac's to the machine. Long hosts and logins stay inside the card.

use std::time::Duration;

use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::tests::{click, open};
use super::{SectionId, Settings};
use crate::test_support::{desktop_done, fake_desktop_routes};

const COMPANY: &str = "gitlab.plataforma.empresa-exemplo.com.br";
const LONG: &str = "ana-souza-acme-engenharia-de-plataforma-e-integracoes-com-parceiros-externos";

fn account(provider: &str, host: &str, login: &str, state: &str, projects: usize) -> Value {
    json!({ "provider": provider, "host": host, "login": login, "state": state,
        "active": true, "renews": false, "projects": projects })
}

fn reach(host: &str, reaches: bool) -> String {
    json!({ "host": host, "reaches": reaches, "provider": "gitlab", "way": "token",
        "tokenPage": format!("https://{host}/tokens") })
    .to_string()
}

fn ask(settings: &Entity<Settings>, port: u16, cx: &mut VisualTestContext) {
    let dir = tempfile::tempdir().unwrap();
    cx.update(|_, cx| {
        settings.update(cx, |settings, cx| {
            settings.set_api(
                crate::data::desktop_api::DesktopApi::new(port, "k"),
                dir.path().to_path_buf(),
                cx,
            )
        })
    });
    cx.run_until_parked();
}

fn inside(cx: &mut VisualTestContext, outer: &'static str, inner: &'static str) {
    let outer = cx.debug_bounds(outer).unwrap_or_else(|| panic!("{outer}"));
    let bounds = cx.debug_bounds(inner).unwrap_or_else(|| panic!("{inner}"));
    assert!(
        bounds.left() >= outer.left() && bounds.right() <= outer.right(),
        "{inner} leaves its card: {bounds:?} in {outer:?}"
    );
}

#[gpui::test]
fn this_macs_accounts_come_in_by_code_and_token_and_leave(cx: &mut TestAppContext) {
    let (settings, cx, _) = open(Some(SectionId::Account), cx);
    let list = |accounts: Value| {
        json!({ "accounts": accounts, "hosts": [
            { "provider": "gitlab", "host": COMPANY, "projects": 3 },
            { "provider": "github", "host": "github.com", "projects": 2 },
        ] })
        .to_string()
    };
    let ana = account("github", "github.com", "ana-souza", "connected", 1);
    let long = account("github", "github.com", LONG, "expired", 0);
    let company = account("gitlab", COMPANY, "ana.souza", "connected", 0);
    const LIST: &str = "/api/v1/machine/code-accounts";
    let flow = |state: Value| {
        let mut flow = json!({ "id": "f1", "providerId": "github" });
        flow.as_object_mut()
            .unwrap()
            .extend(state.as_object().unwrap().clone());
        flow.to_string()
    };
    let (port, server) = fake_desktop_routes(vec![
        (LIST, 200, list(json!([ana]))),
        (
            "/api/v1/machine/code-accounts/check",
            200,
            reach(COMPANY, true),
        ),
        // "Outra conta" on GitHub: the code, then in.
        (
            "/api/v1/machine/sign-in",
            200,
            flow(
                json!({ "state": "prompt", "url": "https://github.com/login/device",
                "userCode": "AB12-CD34", "needsCode": false }),
            ),
        ),
        (
            "/api/v1/machine/sign-in/f1",
            200,
            flow(json!({ "state": "signedIn" })),
        ),
        (LIST, 200, list(json!([ana, long]))),
        (
            "/api/v1/machine/code-accounts/check",
            200,
            reach(COMPANY, true),
        ),
        // "Entrar" on the company's: its token.
        (
            "/api/v1/machine/code-accounts/check",
            200,
            reach(COMPANY, true),
        ),
        (
            "/api/v1/machine/code-accounts/token",
            200,
            r#"{"login":"ana.souza"}"#.into(),
        ),
        (LIST, 200, list(json!([ana, long, company]))),
        // "Sair".
        (
            "/api/v1/machine/code-accounts/sign-out",
            200,
            r#"{"ok":true}"#.into(),
        ),
        (LIST, 200, list(json!([long, company]))),
    ]);
    ask(&settings, port, cx);
    assert!(cx.debug_bounds("code-host-github.com").is_some());
    assert!(
        cx.debug_bounds("code-host-gitlab.plataforma.empresa-exemplo.com.br")
            .is_some()
    );

    click(cx, "code-host-other-github.com");
    assert!(cx.debug_bounds("code-account-code-shown").is_some());
    click(cx, "code-account-copy");
    assert_eq!(
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some("AB12-CD34")
    );
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-account-code").is_none());
    let expired = "code-account-again-github.com-ana-souza-acme-engenharia-de-plataforma-e-integracoes-com-parceiros-externos";
    let more = "code-account-more-github.com-ana-souza-acme-engenharia-de-plataforma-e-integracoes-com-parceiros-externos";
    inside(cx, "code-host-github.com", expired);
    inside(cx, "code-host-github.com", more);

    click(
        cx,
        "code-host-enter-gitlab.plataforma.empresa-exemplo.com.br",
    );
    assert!(cx.debug_bounds("code-account-token-page").is_some());
    click(cx, "code-account-token");
    cx.simulate_input("glpat-exemplo");
    click(cx, "code-account-token-send");
    assert!(cx.debug_bounds("code-account-token-sheet").is_none());

    cx.update(|_, cx| {
        settings.update(cx, |settings, cx| {
            let cards = settings.code_cards(&None).unwrap();
            assert_eq!(cards[0].accounts.len(), 2);
            settings.ask_sign_out(None, cards[0].accounts[0].clone(), cx)
        })
    });
    cx.run_until_parked();
    click(cx, "code-account-leave-ok");
    assert!(desktop_done(&server, || cx.run_until_parked()));
    cx.run_until_parked();
    let seen = server.join().unwrap();
    let body = |path: &str| -> Value {
        let (_, body) = seen
            .iter()
            .find(|(request, _)| request.ends_with(path))
            .unwrap();
        serde_json::from_str(body).unwrap()
    };
    assert_eq!(
        body("/sign-in"),
        json!({ "providerId": "github", "host": "github.com" })
    );
    assert_eq!(
        body("/token"),
        json!({ "provider": "gitlab", "host": COMPANY, "token": "glpat-exemplo" })
    );
    assert_eq!(
        body("/sign-out"),
        json!({ "provider": "github", "host": "github.com", "login": "ana-souza" })
    );
    let left = cx.update(|_, cx| settings.read(cx).code_cards(&None).unwrap());
    assert_eq!(left[0].accounts.len(), 1);
}

#[gpui::test]
fn a_machine_says_what_it_does_not_reach_and_takes_this_macs_accounts(cx: &mut TestAppContext) {
    let (settings, cx, _) = open(Some(SectionId::Account), cx);
    const THERE: &str = "/api/v1/machines/m1/proxy/api/v1/machine/code-accounts";
    const CARRY: &str = "/api/v1/machines/m1/code-accounts/carry";
    let mine = json!([
        account("github", "github.com", "ana-souza", "connected", 2),
        account("github", "github.com", LONG, "connected", 1),
    ]);
    let mut offered = mine.clone();
    for account in offered.as_array_mut().unwrap() {
        account["stays"] = Value::Null;
    }
    let mut renews = account("gitlab", "gitlab.com", "ana.souza", "connected", 0);
    renews["stays"] = json!("renews");
    offered.as_array_mut().unwrap().push(renews);
    let carried = |login: &str, error: Value| json!({ "provider": "github", "host": "github.com", "login": login, "error": error });
    let (port, server) = fake_desktop_routes(vec![
        (
            "/api/v1/machines",
            200,
            json!({ "machines": [{ "id": "m1", "name": "VPS Exemplo",
                "fingerprint": "2CCA-A7FC-F341", "createdAt": "x", "connected": true }],
                "thisComputer": "B514-9BF9-AFCF" })
            .to_string(),
        ),
        (
            "/api/v1/machine/code-accounts",
            200,
            json!({ "accounts": mine, "hosts": [
                { "provider": "github", "host": "github.com", "projects": 2 },
                { "provider": "gitlab", "host": COMPANY, "projects": 3 },
            ] })
            .to_string(),
        ),
        (THERE, 200, r#"{"accounts":[],"hosts":[]}"#.into()),
        // The two hosts are asked at once: the same answer serves both.
        (
            "/api/v1/machines/m1/proxy/api/v1/machine/code-accounts/check",
            200,
            reach(COMPANY, false),
        ),
        (CARRY, 200, json!({ "accounts": offered }).to_string()),
        (
            CARRY,
            200,
            json!({ "accounts": [
                carried("ana-souza", Value::Null),
                carried(LONG, json!("Esta máquina não alcança github.com.")),
            ] })
            .to_string(),
        ),
        (
            CARRY,
            200,
            json!({ "accounts": [carried(LONG, Value::Null)] }).to_string(),
        ),
        (
            THERE,
            200,
            json!({ "accounts": mine, "hosts": [] }).to_string(),
        ),
    ]);
    ask(&settings, port, cx);
    cx.update(|_, cx| {
        settings.update(cx, |settings, cx| {
            settings.set_code_accounts_place(Some("m1".into()), cx)
        })
    });
    cx.run_until_parked();
    // One of them is out of reach, whichever was asked first.
    assert!(cx.debug_bounds("code-host-unreachable").is_some());
    // While it is being asked, no account is offered to it.
    cx.update(|_, cx| {
        settings.update(cx, |settings, cx| {
            settings.asking_for_test(Some("m1".into()), cx)
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-host-asking-github.com").is_some());
    assert!(cx.debug_bounds("code-host-carry-github.com").is_none());

    cx.update(|_, cx| settings.update(cx, |settings, cx| settings.carry_code_accounts("m1", cx)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-carry-0").is_some());
    assert!(cx.debug_bounds("code-carry-1").is_some());
    // The one that renews itself is shown, not offered.
    assert!(cx.debug_bounds("code-carry-stays-2").is_some());
    click(cx, "code-carry-send");
    assert!(cx.debug_bounds("code-carry-again-0").is_none());
    inside(cx, "code-carry-done", "code-carry-again-1");
    click(cx, "code-carry-again-1");
    assert!(cx.debug_bounds("code-carry-again-1").is_none());
    click(cx, "code-carry-ok");
    assert!(desktop_done(&server, || cx.run_until_parked()));
    cx.run_until_parked();
    let seen = server.join().unwrap();
    let sent: Vec<usize> = seen
        .iter()
        .filter(|(request, _)| request.starts_with("POST") && request.ends_with("/carry"))
        .map(|(_, body)| {
            let body: Value = serde_json::from_str(body).unwrap();
            body["accounts"].as_array().unwrap().len()
        })
        .collect();
    assert_eq!(sent, [2, 1]);
    let cards = cx.update(|_, cx| settings.read(cx).code_cards(&Some("m1".into())).unwrap());
    assert!(cards[0].connected() && cards[0].to_carry == 0);
}

#[gpui::test]
fn a_companys_address_is_checked_before_going_on(cx: &mut TestAppContext) {
    let (settings, cx, _) = open(Some(SectionId::Account), cx);
    let (port, _server) = fake_desktop_routes(vec![
        (
            "/api/v1/machine/code-accounts",
            200,
            r#"{"accounts":[],"hosts":[]}"#.into(),
        ),
        (
            "/api/v1/machine/code-accounts/check",
            200,
            reach(COMPANY, true),
        ),
        ("/nunca", 200, "{}".into()),
    ]);
    ask(&settings, port, cx);
    click(cx, "code-accounts-add");
    click(cx, "code-account-option-server");
    cx.simulate_input(COMPANY);
    // Nothing is known of it yet: "Continuar" waits.
    click(cx, "code-account-continue");
    assert!(cx.debug_bounds("code-account-add").is_some());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-account-address-said").is_some());
    click(cx, "code-account-continue");
    assert!(cx.debug_bounds("code-account-token-sheet").is_some());
    click(cx, "code-account-cancel");
    assert!(cx.debug_bounds("code-account-token-sheet").is_none());
}

/// The company's host has its own option, and leads to its own page: never
/// to the public GitLab.
#[gpui::test]
fn a_host_of_the_projects_is_offered_by_its_address(cx: &mut TestAppContext) {
    let (settings, cx, _) = open(Some(SectionId::Account), cx);
    let (port, _server) = fake_desktop_routes(vec![
        (
            "/api/v1/machine/code-accounts",
            200,
            json!({ "accounts": [], "hosts": [
                { "provider": "github", "host": "github.com", "projects": 2 },
                { "provider": "gitlab", "host": COMPANY, "projects": 3 },
            ] })
            .to_string(),
        ),
        (
            "/api/v1/machine/code-accounts/check",
            200,
            reach("github.com", true),
        ),
        (
            "/api/v1/machine/code-accounts/check",
            200,
            reach(COMPANY, true),
        ),
        (
            "/api/v1/machine/code-accounts/check",
            200,
            reach(COMPANY, true),
        ),
        ("/nunca", 200, "{}".into()),
    ]);
    ask(&settings, port, cx);
    click(cx, "code-accounts-add");
    // github.com has its own option already.
    assert!(cx.debug_bounds("code-account-option-known-1").is_none());
    inside(cx, "code-account-add", "code-account-option-known-0");
    click(cx, "code-account-option-known-0");
    click(cx, "code-account-continue");
    assert!(cx.debug_bounds("code-account-token-sheet").is_some());
    let page = settings.read_with(cx, |settings, cx| settings.token_page_for_test(cx));
    assert_eq!(page, Some(format!("https://{COMPANY}/tokens")));
}

/// A host the machine does not reach: its account is shown, never sent.
#[gpui::test]
fn an_account_the_machine_cannot_reach_is_not_offered(cx: &mut TestAppContext) {
    let (settings, cx, _) = open(Some(SectionId::Account), cx);
    let mut company = account("gitlab", COMPANY, "ana.souza", "connected", 3);
    company["stays"] = Value::Null;
    let (port, _server) = fake_desktop_routes(vec![
        (
            "/api/v1/machines/m1/code-accounts/carry",
            200,
            json!({ "accounts": [company] }).to_string(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/machine/code-accounts/check",
            200,
            reach(COMPANY, false),
        ),
        ("/nunca", 200, "{}".into()),
    ]);
    ask(&settings, port, cx);
    cx.update(|_, cx| settings.update(cx, |settings, cx| settings.carry_code_accounts("m1", cx)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-carry-stays-0").is_some());
    assert!(cx.debug_bounds("code-carry-0").is_none());
    // Nothing to send: the click does nothing.
    click(cx, "code-carry-send");
    assert!(cx.debug_bounds("code-carry-stays-0").is_some());
}
