//! The machine's health on the Máquinas page against a fake desktop: the
//! three numbers, "Rodando agora" with each task's memory, the list's line,
//! and "Parar", which stops the turn and ends the task's processes there.

use gpui::TestAppContext;
use serde_json::json;

use super::SectionId;
use super::tests::{click, open};

#[gpui::test]
fn a_machines_page_shows_its_health_and_stops_a_task(cx: &mut TestAppContext) {
    use crate::test_support::fake_desktop_routes;
    let (settings, cx, _) = open(Some(SectionId::Connections), cx);
    let gib = 1024u64 * 1024 * 1024;
    let health = json!({
        "cpuPercent": 18.0, "cores": 4, "memoryUsed": 41 * gib / 10, "memoryTotal": 10 * gib,
        "diskFree": 4 * gib, "diskTotal": 193 * gib, "memoryLevel": "none",
        "diskLevel": "severe", "uptimeSecs": 15 * 86400,
        "tasks": [{ "workspaceId": "w1", "sessionId": "s1", "title": "Testes do relay",
            "project": "dcc", "running": true, "memoryBytes": 3 * gib,
            "heaviest": "cargo test" }]
    })
    .to_string();
    let (port, desktop) =
        fake_desktop_routes(vec![
        (
            "/api/v1/machines",
            200,
            json!({ "machines": [{ "id": "m1", "name": "VPS Hostinger",
                "fingerprint": "2CCA", "createdAt": "x", "connected": true }],
                "thisComputer": "B514" })
            .to_string(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/machine",
            200,
            json!({ "name": "srv", "platform": "linux", "version": "0.3.26", "home": "/home/dcc" })
                .to_string(),
        ),
        ("/api/v1/machines/m1/proxy/api/v1/machine/health", 200, health.clone()),
        ("/api/v1/machines/m1/proxy/api/v1/sessions/s1/abort", 200, "{}".into()),
        (
            "/api/v1/machines/m1/proxy/api/v1/machine/health/stop",
            200,
            json!({ "stopped": 2 }).to_string(),
        ),
        ("/api/v1/machines/m1/proxy/api/v1/machine/health", 200, health),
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
    cx.update(|_, cx| settings.update(cx, |settings, cx| settings.load_health("m1".into(), cx)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("machine-health").is_some());
    assert!(cx.debug_bounds("machine-running-now").is_some());
    // The disk is nearly full: said on the page.
    assert!(cx.debug_bounds("machine-health-warning").is_some());
    let line = cx.update(|_, cx| settings.read(cx).health_line_for_test("m1"));
    assert_eq!(line.as_deref(), Some("1 tarefa rodando · 41%"));

    click(cx, "machine-task-stop-w1");
    cx.run_until_parked();
    drop(settings);
    let seen = desktop.join().unwrap();
    let paths: Vec<&str> = seen.iter().map(|(request, _)| request.as_str()).collect();
    assert!(paths.contains(&"POST /api/v1/machines/m1/proxy/api/v1/sessions/s1/abort"));
    let (_, body) = seen
        .iter()
        .find(|(request, _)| request.ends_with("/machine/health/stop"))
        .expect("the task's processes were ended");
    assert!(body.contains("\"workspaceId\":\"w1\""));
}

/// "Portas das tarefas": a machine without an SSH route asks for one, and
/// "Usar" sends the address to be checked and kept.
#[gpui::test]
fn a_machine_page_takes_its_ssh_address(cx: &mut TestAppContext) {
    use crate::test_support::fake_desktop_routes;
    let (settings, cx, _) = open(Some(SectionId::Connections), cx);
    let (port, desktop) = fake_desktop_routes(vec![
        (
            "/api/v1/machines",
            200,
            json!({ "machines": [{ "id": "m1", "name": "VPS Hostinger",
                "fingerprint": "2CCA", "createdAt": "x", "connected": true }],
                "thisComputer": "B514" })
            .to_string(),
        ),
        (
            "/api/v1/machines/m1/ssh",
            200,
            json!({ "address": null }).to_string(),
        ),
        (
            "/api/v1/machines/m1/ssh",
            200,
            json!({ "address": "dcc@189.24.2.232" }).to_string(),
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
    cx.update(|_, cx| settings.update(cx, |settings, cx| settings.load_ssh_routes(cx)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("machine-ssh-route").is_some());
    cx.update(|_, cx| {
        settings.update(cx, |settings, cx| {
            let field = settings.connections.ssh_field.clone();
            field.update(cx, |input, cx| input.set_text("dcc@189.24.2.232", cx));
        })
    });
    click(cx, "machine-ssh-save-m1");
    cx.run_until_parked();
    let address = cx.update(|_, cx| settings.read(cx).ssh_address_for_test("m1"));
    assert_eq!(address.as_deref(), Some("dcc@189.24.2.232"));
    drop(settings);
    let seen = desktop.join().unwrap();
    let (request, body) = seen.last().unwrap();
    assert_eq!(request, "PUT /api/v1/machines/m1/ssh");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(body).unwrap(),
        json!({ "address": "dcc@189.24.2.232" })
    );
}

/// "DCC nesta máquina": a machine behind this app, with an SSH route and
/// nothing running, is updated from its page.
#[gpui::test]
fn a_machine_behind_this_app_is_updated_from_its_page(cx: &mut TestAppContext) {
    use crate::test_support::fake_desktop_routes;
    let (settings, cx, _) = open(Some(SectionId::Connections), cx);
    let ours = env!("CARGO_PKG_VERSION");
    let health = json!({
        "cpuPercent": 3.0, "cores": 4, "memoryUsed": 1, "memoryTotal": 10,
        "diskFree": 100, "diskTotal": 200, "memoryLevel": "none",
        "diskLevel": "none", "uptimeSecs": 60, "tasks": []
    })
    .to_string();
    let (port, desktop) =
        fake_desktop_routes(vec![
        (
            "/api/v1/machines",
            200,
            json!({ "machines": [{ "id": "m1", "name": "VPS Hostinger",
                "fingerprint": "2CCA", "createdAt": "x", "connected": true }],
                "thisComputer": "B514" })
            .to_string(),
        ),
        (
            "/api/v1/machines/m1/proxy/api/v1/machine",
            200,
            json!({ "name": "srv", "platform": "linux", "version": "0.0.1", "home": "/home/dcc" })
                .to_string(),
        ),
        (
            "/api/v1/machines/m1/ssh",
            200,
            json!({ "address": "dcc@189.24.2.232" }).to_string(),
        ),
        (
            "/api/v1/machines/m1/slots",
            200,
            json!({ "current": "0.0.1", "previous": null }).to_string(),
        ),
        ("/api/v1/machines/m1/proxy/api/v1/machine/health", 200, health),
        (
            "/api/v1/machines/m1/update",
            200,
            json!({ "version": ours }).to_string(),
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
    cx.update(|_, cx| {
        settings.update(cx, |settings, cx| {
            settings.load_ssh_routes(cx);
            settings.load_health("m1".into(), cx);
        })
    });
    cx.run_until_parked();
    cx.update(|_, cx| settings.update(cx, |settings, cx| settings.load_missing_slots(cx)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("machine-upkeep").is_some());
    click(cx, "machine-update-m1");
    cx.run_until_parked();
    drop(settings);
    let seen = desktop.join().unwrap();
    assert!(
        seen.iter()
            .any(|(request, _)| request == "POST /api/v1/machines/m1/update"),
        "{seen:?}"
    );
}

/// "Simulador deste Mac": the machine's agents ask until the switch is on.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_machines_page_lends_this_macs_simulator(cx: &mut TestAppContext) {
    use crate::test_support::fake_desktop_routes;
    let (settings, cx, _) = open(Some(SectionId::Connections), cx);
    let state = |allowed: bool| json!({ "allowed": allowed, "simulators": true }).to_string();
    let (port, desktop) = fake_desktop_routes(vec![
        (
            "/api/v1/machines",
            200,
            json!({ "machines": [{ "id": "m1", "name": "VPS",
                "fingerprint": "2CCA", "createdAt": "x", "connected": true }],
                "thisComputer": "B514" })
            .to_string(),
        ),
        ("/api/v1/machines/m1/simulator", 200, state(false)),
        ("/api/v1/machines/m1/simulator", 200, state(true)),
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
    cx.update(|_, cx| settings.update(cx, |settings, cx| settings.load_machine_simulators(cx)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("machine-simulator").is_some());
    click(cx, "machine-simulator-switch");
    cx.run_until_parked();
    drop(settings);
    let seen = desktop.join().unwrap();
    let (request, body) = seen.last().unwrap();
    assert_eq!(request, "PUT /api/v1/machines/m1/simulator");
    assert!(body.contains("true"));
}
