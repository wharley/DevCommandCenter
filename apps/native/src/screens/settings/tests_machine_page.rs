//! The Máquinas page against a fake desktop: the machines in the list, the
//! first one's page with its agents as its catalog reports them, and the
//! list moving between "Este Mac", the link, the form and the machine.

use gpui::TestAppContext;
use serde_json::json;

use super::SectionId;
use super::tests::{click, open};
use crate::data::machine_agents::AgentState;

fn provider(id: &str, label: &str, health: serde_json::Value, accounts: bool) -> serde_json::Value {
    json!({
        "id": id, "label": label, "description": "", "models": [],
        "capabilities": { "streaming": true, "mcpSupport": "unsupported", "tools": true,
            "vision": true, "resumable": true, "experimental": false,
            "canBeDelegationTarget": true, "canRequestDelegation": true,
            "supportsReadOnlyDelegation": true, "supportsEditDelegation": true,
            "supportsAccounts": accounts },
        "health": health, "enabled": true, "stable": true
    })
}

#[gpui::test]
fn a_machines_page_shows_its_agents_beside_the_list(cx: &mut TestAppContext) {
    use crate::test_support::fake_desktop_routes;
    let (settings, cx, _) = open(Some(SectionId::Connections), cx);
    let catalog = json!({ "repositories": [], "workspaces": [], "providers": [
        provider("gemini", "Gemini",
            json!({ "Unhealthy": { "reason": "failed to execute gemini: No such file or directory (os error 2)" } }),
            false),
        provider("claude_code", "Claude Code", json!("Healthy"), true),
    ] });
    let (port, _desktop) = fake_desktop_routes(vec![
        (
            "/api/v1/machines",
            200,
            json!({ "machines": [{ "id": "m1", "name": "VPS Hostinger",
                "fingerprint": "2CCA-A7FC-F341", "createdAt": "x", "connected": true }],
                "thisComputer": "B514-9BF9-AFCF" })
            .to_string(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/machine",
            200,
            json!({ "name": "srv2181664", "platform": "linux", "version": "0.3.26",
                "home": "/home/dcc" })
            .to_string(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/mobile/catalog",
            200,
            catalog.to_string(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/provider-accounts/status",
            200,
            json!({ "status": { "loggedIn": true, "email": "eu@zedy.com" } }).to_string(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/machine/prepare",
            200,
            json!({ "agents": { "gemini": { "state": "installed" } } }).to_string(),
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
    // The first machine's page, beside the list.
    assert!(cx.debug_bounds("settings-machine-this-mac").is_some());
    assert!(cx.debug_bounds("settings-machine-m1").is_some());
    assert!(cx.debug_bounds("machine-page-m1").is_some());
    assert!(cx.debug_bounds("machine-agent-claude_code").is_some());
    assert!(cx.debug_bounds("machine-agent-gemini").is_some());
    let agents = cx.update(
        |_, cx| match settings.read(cx).connections.machines.agents.get("m1") {
            Some(super::connections::Agents::Read(agents)) => agents.clone(),
            other => panic!("agents not read: {other:?}"),
        },
    );
    assert_eq!(agents[0].id, "claude_code");
    assert_eq!(agents[0].signed_in_as.as_deref(), Some("eu@zedy.com"));
    assert_eq!(agents[1].state, AgentState::NotInstalled);

    // "Instalar" where the agent is missing and DCC knows its installer;
    // nothing to do on a ready one. The machine installs it itself: no
    // terminal opens here.
    assert!(cx.debug_bounds("machine-setup-gemini").is_some());
    assert!(cx.debug_bounds("machine-setup-claude_code").is_none());
    click(cx, "machine-setup-gemini");
    cx.run_until_parked();
    assert!(cx.debug_bounds("machine-setup").is_none());
    let step = cx.update(|_, cx| settings.read(cx).prepare_step("m1", "gemini").cloned());
    assert_eq!(step, Some(crate::data::machine_prepare::Step::Installed));

    click(cx, "settings-machine-this-mac");
    assert!(cx.debug_bounds("machine-page-this-mac").is_some());
    assert!(cx.debug_bounds("machine-page-m1").is_none());
    click(cx, "settings-machine-paste-link");
    assert!(cx.debug_bounds("settings-machine-link-section").is_some());
    click(cx, "settings-server-add");
    assert!(cx.debug_bounds("server-form").is_some());
    // A machine of the list leaves the form.
    click(cx, "settings-machine-m1");
    assert!(cx.debug_bounds("server-form").is_none());
    assert!(cx.debug_bounds("machine-page-m1").is_some());
}

#[gpui::test]
fn an_older_machine_still_installs_in_its_terminal(cx: &mut TestAppContext) {
    use crate::test_support::fake_desktop_routes;
    let (settings, cx, _) = open(Some(SectionId::Connections), cx);
    let catalog = json!({ "repositories": [], "workspaces": [], "providers": [
        provider("gemini", "Gemini",
            json!({ "Unhealthy": { "reason": "failed to execute gemini: No such file or directory (os error 2)" } }),
            false),
    ] });
    // No `/api/v1/machine/prepare` there: a DCC older than it.
    let (port, _desktop) = fake_desktop_routes(vec![
        (
            "/api/v1/machines",
            200,
            json!({ "machines": [{ "id": "m1", "name": "VPS Hostinger",
                "fingerprint": "2CCA-A7FC-F341", "createdAt": "x", "connected": true }],
                "thisComputer": "B514-9BF9-AFCF" })
            .to_string(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/machine",
            200,
            json!({ "name": "srv", "platform": "linux", "version": "0.3.27", "home": "/home/dcc" })
                .to_string(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/mobile/catalog",
            200,
            catalog.to_string(),
        ),
        ("/api/v1/never", 200, "{}".to_string()),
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
    click(cx, "machine-setup-gemini");
    cx.run_until_parked();
    assert!(cx.update(|_, cx| !settings.read(cx).machine_installs_itself("m1")));
    click(cx, "machine-setup-gemini");
    assert!(cx.debug_bounds("machine-setup").is_some());
}
