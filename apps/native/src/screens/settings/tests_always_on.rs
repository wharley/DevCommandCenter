//! "Sempre ligados" on a machine's page, against a fake desktop: the rows
//! as the machine answers them, and the dialog reading a pasted command,
//! what it needs there and a profile of this Mac.

use gpui::TestAppContext;
use serde_json::json;

use super::SectionId;
use super::tests::{click, open};

const SSM: &str = r#"AWS_PROFILE=app AWS_REGION=us-east-2 aws ssm start-session --target i-0abc --parameters '{"portNumber":["5432"],"localPortNumber":["5544"]}'"#;

#[gpui::test]
fn a_command_is_pasted_and_kept_on(cx: &mut TestAppContext) {
    use crate::test_support::fake_desktop_routes;
    let (settings, cx, _) = open(Some(SectionId::Connections), cx);
    let base = "/api/v1/machines/m1/proxy/api/v1/machine";
    let item = |id: &str, name: &str, state: serde_json::Value| {
        let mut item = json!({ "id": id, "name": name, "command": SSM, "port": 5544,
            "access": null });
        item.as_object_mut()
            .unwrap()
            .extend(state.as_object().unwrap().clone());
        item
    };
    let always_on: &'static str = "/api/v1/machines/m1/proxy/api/v1/machine/always-on";
    let check: &'static str = "/api/v1/machines/m1/proxy/api/v1/machine/always-on/check";
    let (port, _desktop) = fake_desktop_routes(vec![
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
            check,
            200,
            json!({ "portTaken": null, "missing": null,
                "aws": { "installed": false, "access": null } })
            .to_string(),
        ),
        (
            always_on,
            200,
            json!({ "items": [
                item("up", "Banco de produção", json!({ "state": "up", "since": 0 })),
                item("key", "Um nome bem comprido para o banco de homologação da loja nova, \
                     com região e tudo", json!({ "state": "key",
                     "message": "A AWS recusou: esta chave não pode abrir o túnel." })),
                item("off", "Fila", json!({ "state": "off" })),
            ] })
            .to_string(),
        ),
    ]);
    assert!(always_on.starts_with(base));
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir(home.path().join(".aws")).unwrap();
    std::fs::write(
        home.path().join(".aws/credentials"),
        "[app]\naws_access_key_id = ID\naws_secret_access_key = SECRET\n",
    )
    .unwrap();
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
    cx.update(|_, cx| settings.update(cx, |settings, cx| settings.poll_always_on(cx)));
    cx.run_until_parked();
    let card = cx.debug_bounds("always-on").expect("the card");
    for id in ["up", "key", "off"] {
        let selector: &'static str = Box::leak(format!("always-on-row-{id}").into_boxed_str());
        let row = cx.debug_bounds(selector).expect("a row");
        assert!(row.right() <= card.right(), "{id} stays in the card");
        assert!(row.size.height < gpui::px(70.0), "{id} keeps its two lines");
    }

    click(cx, "always-on-add");
    assert!(cx.debug_bounds("always-on-dialog").is_some());
    assert!(
        cx.debug_bounds("always-on-needs").is_none(),
        "nothing pasted"
    );
    let dialog = cx.update(|_, cx| settings.read(cx).always_on_dialog_for_test().unwrap());
    cx.update(|_, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_home(home.path().to_path_buf());
            dialog.paste_for_test(SSM, cx);
        })
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert!(cx.debug_bounds("always-on-needs").is_some());
    assert!(cx.debug_bounds("always-on-warning").is_some());
    let read = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            let dialog = dialog.read(cx);
            (dialog.port_for_test(cx), dialog.ready(cx))
        })
    };
    assert_eq!(
        read(cx),
        ("5544".to_string(), false),
        "the access is missing"
    );
    // The profile the command names comes from this Mac.
    click(cx, "always-on-copy-profile");
    assert!(cx.debug_bounds("always-on-access-error").is_none());
    assert_eq!(read(cx), ("5544".to_string(), true));
    // A pasted key waits for both parts.
    click(cx, "always-on-paste-key");
    assert!(cx.debug_bounds("always-on-key").is_some());
    assert!(!read(cx).1);
    assert!(
        cx.debug_bounds("always-on-key-region").is_none(),
        "said by the command"
    );
    // In a short window the footer stays in reach.
    cx.simulate_resize(gpui::size(gpui::px(900.0), gpui::px(480.0)));
    cx.run_until_parked();
    let save = cx.debug_bounds("always-on-save").expect("the footer");
    assert!(save.bottom() <= gpui::px(480.0), "{save:?}");
    // Esc leaves from any field.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("always-on-dialog").is_none());
}
