//! Provedores "em [máquina ▾]" against a fake desktop: the machine's agents
//! as its catalog reports them, who runs them there, their plan usage, and
//! turning one off on the machine.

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
            "/api/v1/machines/m1/proxy/api/v1/mobile/catalog",
            200,
            catalog.clone(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/mobile/catalog",
            200,
            catalog.clone(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/mobile/catalog",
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
    assert!(cx.debug_bounds("providers-place").is_some());
    click(cx, "providers-place");
    click(cx, "providers-place-m1");
    cx.run_until_parked();
    assert!(cx.debug_bounds("settings-providers-machine").is_some());
    assert!(
        cx.debug_bounds("settings-machine-provider-claude_code")
            .is_some()
    );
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
    click(cx, "providers-place");
    click(cx, "providers-place-this-mac");
    assert!(cx.debug_bounds("settings-providers-machine").is_none());
    assert!(cx.debug_bounds("settings-providers").is_some());
}
