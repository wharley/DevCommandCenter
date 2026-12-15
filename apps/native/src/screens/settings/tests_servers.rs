//! "Adicionar servidor" on the Máquinas page against a fake desktop: the
//! form with `~/.ssh/config`'s names, the key asked about before anything,
//! the password sent once and cleared, the steps read until the machine is
//! ready, and a failure that says nothing changed.

use gpui::TestAppContext;
use serde_json::json;

use super::SectionId;
use super::tests::open;

fn job(state: &str, steps: serde_json::Value, outcome: serde_json::Value) -> String {
    let mut outcome = outcome;
    outcome["state"] = json!(state);
    json!({ "job": { "id": "j1", "name": "VPS Hostinger", "address": "root@189.24.2.232",
        "steps": steps, "outcome": outcome } })
    .to_string()
}

#[gpui::test]
fn a_server_is_added_after_its_key_is_confirmed(cx: &mut TestAppContext) {
    use crate::test_support::fake_desktop_routes;
    let (settings, cx, _) = open(Some(SectionId::Connections), cx);
    let probe = json!([{ "step": "probe", "state": "done", "detail": "Ubuntu 26.04", "seconds": 2 },
        { "step": "engine", "state": "running" }]);
    let all = json!([{ "step": "probe", "state": "done" }, { "step": "user", "state": "done" },
        { "step": "engine", "state": "done", "detail": "DCC 0.3.24" },
        { "step": "service", "state": "done" }, { "step": "pair", "state": "done" }]);
    let (port, desktop) = fake_desktop_routes(vec![
        (
            "/api/v1/machines",
            200,
            json!({ "machines": [], "thisComputer": "B514-9BF9-AFCF" }).to_string(),
        ),
        (
            "/api/v1/servers/ssh-hosts",
            200,
            json!({ "hosts": [{ "alias": "srv-hostinger", "host": "189.24.2.232", "port": 22,
                "user": "root" }] })
            .to_string(),
        ),
        (
            "/api/v1/servers/check",
            200,
            json!({ "target": { "host": "189.24.2.232", "port": 22, "user": "root" },
                "trust": { "state": "unknown", "kind": "ssh-ed25519",
                    "fingerprint": "SHA256:Nmzh" } })
            .to_string(),
        ),
        ("/api/v1/servers/trust", 200, r#"{"ok":true}"#.into()),
        (
            "/api/v1/servers",
            200,
            job(
                "running",
                json!([{ "step": "probe", "state": "running" }]),
                json!({}),
            ),
        ),
        (
            "/api/v1/servers/jobs/j1",
            200,
            job("running", probe, json!({})),
        ),
        (
            "/api/v1/servers/jobs/j1",
            200,
            job(
                "ready",
                all,
                json!({ "machineId": "m1", "version": "0.3.24" }),
            ),
        ),
        (
            "/api/v1/machines",
            200,
            json!({ "machines": [{ "id": "m1", "name": "VPS Hostinger",
                "fingerprint": "2CCA-A7FC-F341", "createdAt": "x", "connected": true }],
                "thisComputer": "B514-9BF9-AFCF" })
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
    assert!(cx.debug_bounds("settings-machine-this-mac").is_some());
    assert!(cx.debug_bounds("settings-machine-link-section").is_none());

    super::tests::click(cx, "settings-server-add");
    assert!(cx.debug_bounds("server-form").is_some());
    assert!(cx.debug_bounds("server-ssh-hosts").is_some());
    // Connecting with no password and no key is refused here.
    cx.update(|_, cx| {
        settings.update(cx, |settings, cx| {
            let servers = &settings.connections.servers;
            let (address, name) = (servers.address.clone(), servers.name.clone());
            address.update(cx, |input, cx| input.set_text("root@189.24.2.232", cx));
            name.update(cx, |input, cx| input.set_text("VPS Hostinger", cx));
            settings.connect_server(cx);
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("server-error").is_some());
    cx.update(|_, cx| {
        settings.update(cx, |settings, cx| {
            let password = settings.connections.servers.password.clone();
            password.update(cx, |input, cx| input.set_text("s3nha", cx));
            settings.connect_server(cx);
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("server-confirm-key").is_some());

    super::tests::click(cx, "server-key-trust");
    assert!(cx.debug_bounds("server-steps").is_some());
    let cleared = cx.update(|_, cx| {
        settings
            .read(cx)
            .connections
            .servers
            .password
            .read(cx)
            .text()
            .is_empty()
    });
    assert!(cleared, "the password is not kept on the screen");
    for _ in 0..2 {
        cx.update(|_, cx| {
            settings.update(cx, |settings, cx| {
                settings.connections.servers.force_read();
                settings.follow_server_job(cx)
            })
        });
        cx.run_until_parked();
    }
    assert!(cx.debug_bounds("server-step-pair").is_some());
    assert!(cx.debug_bounds("server-add-another").is_some());
    assert!(cx.debug_bounds("server-stop").is_none());

    let seen = desktop.join().unwrap();
    let add = seen
        .iter()
        .find(|(request, _)| request == "POST /api/v1/servers")
        .unwrap();
    let body: serde_json::Value = serde_json::from_str(&add.1).unwrap();
    assert_eq!(body["address"], "root@189.24.2.232");
    assert_eq!(body["password"], "s3nha");
    assert_eq!(body["name"], "VPS Hostinger");
    let trust = seen
        .iter()
        .find(|(request, _)| request == "POST /api/v1/servers/trust")
        .unwrap();
    assert!(trust.1.contains("SHA256:Nmzh"));
    super::tests::click(cx, "server-close");
    assert!(cx.debug_bounds("settings-machine-m1").is_some());
}

#[gpui::test]
fn a_failure_before_any_change_says_so(cx: &mut TestAppContext) {
    use crate::test_support::fake_desktop_routes;
    let (settings, cx, _) = open(Some(SectionId::Connections), cx);
    let (port, _desktop) = fake_desktop_routes(vec![(
        "/api/v1/servers/jobs/j1",
        200,
        job(
            "failed",
            json!([{ "step": "probe", "state": "failed" }]),
            json!({ "reason": "a máquina não tem o que o DCC precisa", "changed": false,
                "problems": [{ "blocking": true, "what": "/home está com noexec",
                    "fix": "remonte sem noexec" }] }),
        ),
    )]);
    let dir = tempfile::tempdir().unwrap();
    cx.update(|_, cx| {
        settings.update(cx, |settings, cx| {
            settings.page = true;
            settings.set_api(
                crate::data::desktop_api::DesktopApi::new(port, "k"),
                dir.path().to_path_buf(),
                cx,
            );
            settings.connections.servers.show_job_for_test(cx);
            settings.follow_server_job(cx);
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("server-retry").is_some());
    assert!(cx.debug_bounds("server-copy").is_some());
    let text = cx.update(|_, cx| {
        let job = settings
            .read(cx)
            .connections
            .servers
            .job()
            .cloned()
            .unwrap();
        (job.outcome.changed, job.outcome.problems.len())
    });
    assert_eq!(text, (Some(false), 1));
}
