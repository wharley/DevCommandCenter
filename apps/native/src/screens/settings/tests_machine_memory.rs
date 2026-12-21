//! "Memória dos projetos" on a machine's page, against a fake desktop: the
//! line as the DCC here answers it, and its switch.

use gpui::TestAppContext;
use serde_json::json;

use super::SectionId;
use super::tests::{click, open};

#[gpui::test]
fn the_line_stays_in_its_card_and_its_switch_stops_the_exchange(cx: &mut TestAppContext) {
    use crate::test_support::fake_desktop_routes;
    let (settings, cx, _) = open(Some(SectionId::Connections), cx);
    let memory = "/api/v1/machines/m1/memory";
    let name = "uma-loja-com-um-nome-bem-comprido-que-nao-cabe-numa-linha-de-cartao-nenhuma";
    let (port, desktop) = fake_desktop_routes(vec![
        (
            "/api/v1/machines",
            200,
            json!({ "machines": [{ "id": "m1", "name": "VPS Central",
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
            memory,
            200,
            json!({ "state": "current", "projects": [name, "api"], "checked": 0 }).to_string(),
        ),
        (memory, 200, json!({ "state": "off" }).to_string()),
    ]);
    let home = tempfile::tempdir().unwrap();
    cx.update(|_, cx| {
        settings.update(cx, |settings, cx| {
            settings.page = true;
            settings.set_api(
                crate::data::desktop_api::DesktopApi::new(port, "k"),
                home.path().to_path_buf(),
                cx,
            )
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("machine-memory").is_none(), "not read yet");
    cx.update(|_, cx| settings.update(cx, |settings, cx| settings.poll_machine_memory(cx)));
    cx.run_until_parked();

    let card = cx.debug_bounds("machine-memory").expect("the line");
    let text = cx.debug_bounds("machine-memory-text").expect("its text");
    let switch = cx
        .debug_bounds("machine-memory-switch")
        .expect("its switch");
    assert!(text.right() <= switch.left(), "{text:?} {switch:?}");
    assert!(switch.right() <= card.right());
    assert!(card.size.height < gpui::px(70.0), "two lines: {card:?}");

    click(cx, "machine-memory-switch");
    cx.run_until_parked();
    assert!(cx.debug_bounds("machine-memory").is_some());
    let asked = desktop.join().unwrap();
    let (path, body) = asked.last().unwrap();
    assert_eq!(path, &format!("POST {memory}"));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(body).unwrap(),
        json!({ "on": false })
    );
}
