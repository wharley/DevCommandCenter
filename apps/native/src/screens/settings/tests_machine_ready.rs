//! "Preparar a VPS" and "Entrar" against a fake desktop and machine: the
//! pill counts what is left, the sheet lists it, and "Entrar" on Grok shows
//! the link the machine read out of its login, closing once it says so.

use std::time::Duration;

use gpui::TestAppContext;
use serde_json::json;

use super::SectionId;
use super::tests::{click, open};
use crate::data::machine_audio::AudioStep;

fn provider(id: &str, label: &str, health: serde_json::Value) -> serde_json::Value {
    json!({
        "id": id, "label": label, "description": "", "models": [],
        "capabilities": { "streaming": true, "mcpSupport": "unsupported", "tools": true,
            "vision": true, "resumable": true, "experimental": false,
            "canBeDelegationTarget": true, "canRequestDelegation": true,
            "supportsReadOnlyDelegation": true, "supportsEditDelegation": true },
        "health": health, "enabled": true, "stable": true
    })
}

#[gpui::test]
fn the_sheet_lists_what_is_left_and_entrar_signs_in_there(cx: &mut TestAppContext) {
    use crate::test_support::fake_desktop_routes;
    let (settings, cx, _) = open(Some(SectionId::Connections), cx);
    let signed_out =
        json!({ "Unhealthy": { "reason": "Grok is not signed in: run `grok login` first" } });
    // This Mac uses Claude and Grok.
    let mac = json!({ "repositories": [], "workspaces": [], "providers": [
        provider("claude_code", "Claude Code", json!("Healthy")),
        provider("grok", "Grok Build", json!("Healthy")),
    ] });
    let machine = json!({ "repositories": [], "workspaces": [], "providers": [
        provider("claude_code", "Claude Code", json!("Healthy")),
        provider("grok", "Grok Build", signed_out),
    ] });
    let flow = |state: serde_json::Value| {
        let mut flow = json!({ "id": "f1", "providerId": "grok", "accountId": null });
        flow.as_object_mut()
            .unwrap()
            .extend(state.as_object().unwrap().clone());
        flow.to_string()
    };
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
        // Each route answers once: Provedores reads this Mac's catalog too.
        ("/api/v1/mobile/catalog?own=1", 200, mac.to_string()),
        ("/api/v1/mobile/catalog?own=1", 200, mac.to_string()),
        ("/api/v1/mobile/catalog?own=1", 200, mac.to_string()),
        (
            "/api/v1/machines/m1/proxy/api/v1/mobile/catalog?own=1",
            200,
            machine.to_string(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/machine/prepare",
            200,
            json!({ "agents": {}, "git": { "state": "copied", "name": "W", "email": "w@x" },
                "audio": { "state": "missing" } })
            .to_string(),
        ),
        // "Instalar" on the audio: it downloads, then it is there.
        (
            "/api/v1/machines/m1/proxy/api/v1/machine/prepare",
            200,
            json!({ "agents": {}, "git": { "state": "copied", "name": "W", "email": "w@x" },
                "audio": { "state": "installing", "percent": 42 } })
            .to_string(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/machine/prepare",
            200,
            json!({ "agents": {}, "git": { "state": "copied", "name": "W", "email": "w@x" },
                "audio": { "state": "installed" } })
            .to_string(),
        ),
        (
            "/api/v1/machine/code-accounts",
            200,
            json!({ "accounts": [], "hosts": [
                { "provider": "github", "host": "github.com", "projects": 2 }] })
            .to_string(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/machine/code-accounts",
            200,
            json!({ "accounts": [{ "provider": "github", "host": "github.com",
                "login": "ana", "state": "connected" }], "hosts": [] })
            .to_string(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/machine/sign-in",
            200,
            flow(json!({ "state": "prompt", "url": "https://cursor.com/x",
                "userCode": null, "needsCode": false })),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/machine/sign-in/f1",
            200,
            flow(json!({ "state": "signedIn" })),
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
    // Claude, Grok, GitHub, the git name and the audio: Grok and the audio
    // are left (this machine was already in use: nothing downloads alone).
    let list = cx
        .update(|_, cx| settings.read(cx).machine_checklist("m1"))
        .expect("the checklist");
    assert_eq!((list.done, list.total), (3, 5));
    assert_eq!(list.alone.audio, Some(AudioStep::Missing));
    assert!(cx.debug_bounds("machine-ready-pill").is_some());

    click(cx, "machine-ready-continue");
    assert!(cx.debug_bounds("machine-ready").is_some());
    assert!(cx.debug_bounds("machine-ready-row-grok").is_some());
    assert!(cx.debug_bounds("machine-ready-row-github.com").is_some());

    // The audio's row: one click downloads it there, and it counts.
    assert!(cx.debug_bounds("machine-ready-audio-row").is_some());
    let audio = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| settings.read(cx).prepare_snapshot("m1").audio)
    };
    click(cx, "machine-ready-audio");
    assert_eq!(audio(cx), Some(AudioStep::Installing { percent: 42 }));
    assert!(
        cx.debug_bounds("machine-ready-audio").is_none(),
        "no button while it installs"
    );
    cx.executor().advance_clock(Duration::from_secs(4));
    cx.run_until_parked();
    assert_eq!(audio(cx), Some(AudioStep::Installed));

    // "Entrar" shows the machine's login here, over the sheet.
    click(cx, "machine-ready-grok");
    assert!(cx.debug_bounds("machine-sign-in").is_some());
    assert!(cx.debug_bounds("machine-sign-in-open-again").is_some());
    // The machine says it signed in: the dialog closes by itself.
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(cx.debug_bounds("machine-sign-in").is_none());
    assert!(cx.update(|_, cx| settings.read(cx).connections.machines.sign_in.is_none()));
}
