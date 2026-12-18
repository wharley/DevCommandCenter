//! Provedores with a machine chosen, against a fake desktop: the machine's
//! agents as its catalog reports them, who runs them there, their plan
//! usage, turning one off on the machine, and adding an account there.

use gpui::TestAppContext;
use serde_json::json;

use super::SectionId;
use super::tests::{click, open};

fn provider(id: &str, label: &str, health: serde_json::Value) -> serde_json::Value {
    json!({
        "id": id, "label": label, "description": "",
        "models": [{ "id": "m", "label": format!("{label} Max"), "description": "",
                     "recommended": true, "effortLevels": [] }],
        "capabilities": { "streaming": true, "mcpSupport": "unsupported", "tools": true,
            "vision": true, "resumable": true, "experimental": false,
            "canBeDelegationTarget": true, "canRequestDelegation": true,
            "supportsReadOnlyDelegation": true, "supportsEditDelegation": true,
            "supportsAccounts": true, "supportsAccountUsage": true },
        "health": health, "enabled": true, "stable": true
    })
}

#[gpui::test]
fn provedores_shows_a_machines_agents_when_chosen(cx: &mut TestAppContext) {
    use crate::test_support::fake_desktop_routes;
    let (settings, cx, _) = open(Some(SectionId::Model), cx);
    let catalog = json!({ "repositories": [], "workspaces": [], "providers": [
        provider("claude_code", "Claude Code", json!("Healthy")),
        provider("gemini", "Gemini",
            json!({ "Unhealthy": { "reason": "failed to execute gemini: No such file or directory (os error 2)" } })),
    ] })
    .to_string();
    let status = json!({ "status": { "loggedIn": true, "email": "dcc@vps.dev", "plan": "max" } })
        .to_string();
    let usage = json!({ "usage": { "providerId": "claude_code", "state": "available",
        "windows": [{ "id": "five_hour", "usedPercent": 38.0, "remainingPercent": 62.0,
                      "isExhausted": false }],
        "updatedAt": "x", "isCached": false } })
    .to_string();
    let machines = json!({ "machines": [{ "id": "m1", "name": "VPS Hostinger",
        "fingerprint": "F", "createdAt": "x", "connected": true }], "thisComputer": "T" })
    .to_string();
    let card = json!({ "name": "srv", "platform": "linux", "version": "0.3.26",
        "home": "/home/dcc" })
    .to_string();
    let (port, _desktop) = fake_desktop_routes(vec![
        ("/api/v1/machines", 200, machines.clone()),
        ("/api/v1/machines", 200, machines),
        (
            "/api/v1/machines/m1/proxy/api/v1/machine",
            200,
            card.clone(),
        ),
        ("/api/v1/machines/m1/proxy/api/v1/machine", 200, card),
        (
            "/api/v1/machines/m1/proxy/api/v1/mobile/catalog?own=1",
            200,
            catalog.clone(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/mobile/catalog?own=1",
            200,
            catalog.clone(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/mobile/catalog?own=1",
            200,
            catalog,
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/provider-accounts/status",
            200,
            status.clone(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/provider-accounts/status",
            200,
            status.clone(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/provider-accounts/status",
            200,
            status,
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/provider-accounts/usage",
            200,
            usage,
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/providers/claude_code/availability",
            200,
            "{}".into(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/cli-updates",
            200,
            json!({ "updates": [{ "providerId": "claude_code", "installed": "2.1.331 (Claude Code)",
                "latest": "2.1.332", "terminalCommand": "claude update" }] })
            .to_string(),
        ),
    ]);
    let dir = tempfile::tempdir().unwrap();
    cx.update(|_, cx| {
        settings.update(cx, |settings, cx| {
            settings.page = true;
            settings.set_api(
                crate::data::desktop_api::DesktopApi::new(port, "k"),
                dir.path().to_path_buf(),
                cx,
            )
        })
    });
    cx.run_until_parked();
    // The places sit in the page's head: this Mac, the machine and "+".
    assert!(cx.debug_bounds("providers-place-this-mac").is_some());
    assert!(cx.debug_bounds("providers-place-add").is_some());
    click(cx, "providers-place-m1");
    cx.run_until_parked();
    assert!(cx.debug_bounds("settings-providers-machine").is_some());
    assert!(cx.debug_bounds("providers-machine-hostnote").is_some());
    assert!(cx.debug_bounds("provider-where").is_some());
    assert!(
        cx.debug_bounds("settings-machine-provider-claude_code")
            .is_some()
    );
    // Its own login there, in the Contas card.
    assert!(cx.debug_bounds("machine-account-default").is_some());
    assert!(cx.debug_bounds("machine-account-add").is_some());
    assert!(
        cx.debug_bounds("settings-machine-provider-gemini")
            .is_some()
    );
    let (who, used) = cx.update(|_, cx| {
        let on = &settings.read(cx).providers.machine;
        (
            on.who.get("claude_code").cloned(),
            on.usage
                .get("claude_code")
                .map(|usage| usage.windows[0].used_percent),
        )
    });
    assert_eq!(who.as_deref(), Some("dcc@vps.dev · max"));
    // A newer Claude Code is out there: updated in a shell of the machine.
    assert!(cx.debug_bounds("machine-cli-update-claude_code").is_some());
    assert_eq!(used, Some(38.0));

    // Off on the machine.
    click(cx, "settings-machine-provider-enabled");
    cx.run_until_parked();
    let enabled = cx.update(|_, cx| settings.read(cx).providers.machine.catalog[0].enabled);
    assert!(!enabled, "the machine turned it off");

    // A missing one offers its installer, run on the machine.
    click(cx, "settings-machine-provider-gemini");
    assert!(cx.debug_bounds("machine-setup-gemini").is_some());
    // Not installed: nothing to update.
    assert!(
        cx.debug_bounds("settings-machine-provider-update")
            .is_none()
    );

    // Back to this computer.
    click(cx, "providers-place-this-mac");
    assert!(cx.debug_bounds("settings-providers-machine").is_none());
    assert!(cx.debug_bounds("settings-providers").is_some());
}

#[gpui::test]
fn adicionar_conta_signs_a_new_account_in_there_and_names_it(cx: &mut TestAppContext) {
    use crate::test_support::fake_desktop_routes;
    let (settings, cx, _) = open(Some(SectionId::Model), cx);
    let catalog = json!({ "repositories": [], "workspaces": [], "providers": [
        provider("claude_code", "Claude Code", json!("Healthy")),
    ] })
    .to_string();
    let status = json!({ "status": { "loggedIn": true, "email": "dcc@vps.dev" } }).to_string();
    let machines = json!({ "machines": [{ "id": "m1", "name": "VPS Hostinger",
        "fingerprint": "F", "createdAt": "x", "connected": true }], "thisComputer": "T" })
    .to_string();
    let flow = |state: serde_json::Value| {
        let mut flow = json!({ "id": "f1", "providerId": "claude_code", "accountId": "acc-1" });
        flow.as_object_mut()
            .unwrap()
            .extend(state.as_object().unwrap().clone());
        flow.to_string()
    };
    let mut routes = vec![
        ("/api/v1/machines", 200, machines),
        (
            "/api/v1/machines/m1/proxy/api/v1/machine",
            200,
            json!({ "name": "srv", "platform": "linux", "version": "0.3.28", "home": "/home/dcc" })
                .to_string(),
        ),
        // The page reads the accounts there first; then "Adicionar conta"
        // asks the machine for a new one…
        (
            "/api/v1/machines/m1/proxy/api/v1/provider-accounts",
            200,
            json!({ "accounts": [] }).to_string(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/provider-accounts",
            200,
            json!({ "account": { "id": "acc-1", "providerId": "claude_code",
                "label": "Nova conta", "configDir": "/home/dcc/.dcc/a", "managed": true,
                "createdAt": "x" } })
            .to_string(),
        ),
        // …and signs it in there.
        (
            "/api/v1/machines/m1/proxy/api/v1/machine/sign-in",
            200,
            flow(json!({ "state": "prompt", "url": "https://claude.ai/oauth",
                "userCode": null, "needsCode": true })),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/machine/sign-in/f1/code",
            200,
            flow(json!({ "state": "signedIn" })),
        ),
    ];
    for _ in 0..6 {
        routes.push((
            "/api/v1/machines/m1/proxy/api/v1/mobile/catalog?own=1",
            200,
            catalog.clone(),
        ));
        routes.push((
            "/api/v1/machines/m1/proxy/api/v1/provider-accounts/status",
            200,
            status.clone(),
        ));
        routes.push((
            "/api/v1/machines/m1/proxy/api/v1/provider-accounts/status",
            200,
            status.clone(),
        ));
    }
    let (port, _desktop) = fake_desktop_routes(routes);
    let dir = tempfile::tempdir().unwrap();
    cx.update(|_, cx| {
        settings.update(cx, |settings, cx| {
            settings.page = true;
            settings.set_api(
                crate::data::desktop_api::DesktopApi::new(port, "k"),
                dir.path().to_path_buf(),
                cx,
            )
        })
    });
    cx.run_until_parked();
    click(cx, "providers-place-m1");
    cx.run_until_parked();
    click(cx, "machine-account-add");
    cx.run_until_parked();
    // The same login dialog, asking the new account's name too.
    assert!(cx.debug_bounds("machine-sign-in").is_some());
    assert!(cx.debug_bounds("machine-sign-in-paste").is_some());
    assert!(cx.debug_bounds("machine-sign-in-name").is_some());
    assert!(cx.debug_bounds("machine-sign-in-terminal").is_none());
    let dialog = cx.update(|_, cx| {
        settings
            .read(cx)
            .connections
            .machines
            .sign_in
            .as_ref()
            .map(|open| open.dialog.clone())
            .expect("the dialog")
    });
    cx.update(|_, cx| dialog.update(cx, |dialog, cx| dialog.type_for_test("CODE#1", "Zedy", cx)));
    // The new account and the name typed for it, renamed once it is in.
    let named = cx.update(|_, cx| dialog.read(cx).new_account(cx));
    assert_eq!(named, Some(("acc-1".to_string(), "Zedy".to_string())));
    click(cx, "machine-sign-in-send");
    cx.run_until_parked();
    assert!(cx.debug_bounds("machine-sign-in").is_none());
}
