//! "Navegador das tarefas" in "Preparar a VPS" against a fake desktop and
//! machine: it counts in the pill, "Liberar" tries this Mac's key, a refusal
//! asks for the password, and once allowed the machine downloads it at once.

use gpui::TestAppContext;
use serde_json::json;

use super::SectionId;
use super::tests::{click, open};
use crate::data::machine_browser::BrowserStep;

fn provider(id: &str, label: &str) -> serde_json::Value {
    json!({
        "id": id, "label": label, "description": "", "models": [],
        "capabilities": { "streaming": true, "mcpSupport": "unsupported", "tools": true,
            "vision": true, "resumable": true, "experimental": false,
            "canBeDelegationTarget": true, "canRequestDelegation": true,
            "supportsReadOnlyDelegation": true, "supportsEditDelegation": true },
        "health": "Healthy", "enabled": true, "stable": true
    })
}

#[gpui::test]
fn liberar_asks_for_the_password_only_when_the_key_is_refused_then_downloads(
    cx: &mut TestAppContext,
) {
    use crate::test_support::fake_desktop_routes;
    let (settings, cx, _) = open(Some(SectionId::Connections), cx);
    let catalog = json!({ "repositories": [], "workspaces": [],
        "providers": [provider("claude_code", "Claude Code")] });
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
        ("/api/v1/mobile/catalog?own=1", 200, catalog.to_string()),
        ("/api/v1/mobile/catalog?own=1", 200, catalog.to_string()),
        ("/api/v1/mobile/catalog?own=1", 200, catalog.to_string()),
        (
            "/api/v1/machines/m1/proxy/api/v1/mobile/catalog?own=1",
            200,
            catalog.to_string(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/machine/prepare",
            200,
            json!({ "agents": {}, "git": { "state": "copied", "name": "W", "email": "w@x" },
                "browser": { "state": "needsAdmin" } })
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
        // This Mac's key as root: refused.
        (
            "/api/v1/machines/m1/browser/allow",
            409,
            json!({ "error": { "code": "admin_denied",
                "message": "A máquina não aceitou entrar como root com essa senha ou chave." } })
            .to_string(),
        ),
        // With the password: allowed.
        (
            "/api/v1/machines/m1/browser/allow",
            200,
            json!({ "state": "allowed" }).to_string(),
        ),
        // Then the machine is asked to download it: only that answer says
        // it is installing.
        (
            "/api/v1/machines/m1/proxy/api/v1/machine/prepare",
            200,
            json!({ "agents": {}, "git": { "state": "copied", "name": "W", "email": "w@x" },
                "browser": { "state": "installing", "percent": 42 } })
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
    // Claude, GitHub, the git name and the browser: only the browser is left.
    let count = |cx: &mut gpui::VisualTestContext| {
        let list = cx
            .update(|_, cx| settings.read(cx).machine_checklist("m1"))
            .expect("the checklist");
        (list.done, list.total)
    };
    assert_eq!(count(cx), (3, 4));

    click(cx, "machine-ready-continue");
    assert!(cx.debug_bounds("machine-ready-browser-row").is_some());
    assert!(cx.debug_bounds("machine-ready-browser-password").is_none());

    // The key is refused: the password field shows, the button goes.
    click(cx, "machine-ready-browser");
    assert!(cx.debug_bounds("machine-ready-browser-password").is_some());
    assert!(cx.debug_bounds("machine-ready-browser").is_none());

    // Without a password nothing is sent; with one it is allowed.
    click(cx, "machine-ready-browser-password-allow");
    assert!(cx.debug_bounds("machine-ready-browser-password").is_some());
    click(cx, "machine-ready-browser-password");
    cx.simulate_input("s3gredo");
    click(cx, "machine-ready-browser-password-allow");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| settings.read(cx).prepare_snapshot("m1").browser),
        Some(BrowserStep::Installing { percent: 42 })
    );
    assert!(cx.debug_bounds("machine-ready-browser-password").is_none());
    assert!(cx.debug_bounds("machine-ready-browser").is_none());
    // Green only once it is downloaded and tried out there.
    assert_eq!(count(cx), (3, 4));
}
