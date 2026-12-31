//! A test's card driven headlessly: the OK it asks for, "Já fiz" and
//! "Parar" on the wire, an answer that came too late, and what a finished
//! test shows. The picture test draws every phase with Metal:
//! `DCC_TEST_CARD_PICTURE=/tmp/card cargo test test_card_picture -- --ignored`.

use std::rc::Rc;
use std::sync::Arc;

use dcc_core::domain::session::SessionEventRecord;
use dcc_core::domain::timeline::project_session;
use gpui::{Modifiers, TestAppContext, VisualTestContext, WindowAppearance};
use serde_json::{Value, json};

use super::ConversationView;
use super::test_files::Bringing;
use crate::data::conversation::Conversation;
use crate::data::desktop_api::DesktopApi;
use crate::test_support::fake_desktop_routes;
use crate::theme::{Theme, ThemePreference};

const ID: &str = "test-0123456789abcdef0123456789abcdef";

static READS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn run(phase: &str) -> Value {
    json!({
        "id": ID,
        "phase": phase,
        "environment": "Homologação da integração Trevofy com o checkout novo",
        "url": "https://homologacao.checkout-integracao-trevofy-v2.loja-exemplo.com/carrinho?token=x",
        "account": "Lojista de teste",
        "commit": "4f1c2a9d5e",
        "flows": [
            { "name": "Entrar na conta", "steps": 2 },
            { "name": "Comprar com cartão em até 12 parcelas sem juros usando cupom", "steps": 4 },
        ],
        "attempt": 1,
    })
}

fn ended(phase: &str, second: &str, note: &str) -> Value {
    let mut run = run(phase);
    run["flows"][0]["status"] = json!("passed");
    run["flows"][0]["note"] = json!("Entrou e abriu o painel do lojista");
    run["flows"][1]["status"] = json!(second);
    run["flows"][1]["note"] = json!(note);
    run["notTested"] = json!(["pagamento por Pix, que não tem ambiente de teste"]);
    run["browser"] = json!("WebKit, como no Safari");
    run
}

fn conversation(run: Value, open: bool) -> Conversation {
    // The timeline says it, not the record: an edit came after the test.
    let outdated = run["outdated"] == json!(true);
    let mut kinds = vec![
        json!({ "type": "turn_started", "turnId": "t1", "prompt": "Mostra as parcelas no checkout" }),
        json!({ "type": "test_run_updated", "turnId": "t1", "run": run }),
    ];
    if !open {
        kinds.push(json!({ "type": "turn_completed", "turnId": "t1" }));
    }
    let events: Vec<SessionEventRecord> = kinds
        .into_iter()
        .enumerate()
        .map(|(index, kind)| {
            serde_json::from_value(json!({
                "eventId": format!("evt-{index}"),
                "sessionId": "s-1",
                "sequence": index + 1,
                "occurredAt": format!("2026-12-30T12:00:{index:02}Z"),
                "kind": kind,
            }))
            .unwrap()
        })
        .collect();
    let mut rows = project_session(&events, "s-1");
    for run in rows.iter_mut().filter_map(|row| row.test_run.as_mut()) {
        run.outdated = outdated;
    }
    Conversation {
        task_id: "w-1".into(),
        session_id: Some("s-1".into()),
        provider_id: Some("codex".into()),
        running: open,
        rows: Arc::new(rows),
        // Each state is a later read of the same conversation.
        last_sequence: READS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        ..Conversation::default()
    }
}

fn show(view: &gpui::Entity<ConversationView>, run: Value, open: bool, cx: &mut VisualTestContext) {
    view.update(cx, |view, cx| {
        view.task_id = Some("w-1".into());
        view.loading = false;
        view.apply(Rc::new(conversation(run, open)), cx);
    });
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    cx.run_until_parked();
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} on screen"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn the_person_answers_a_test_where_it_is_asked(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    const PATH: &str = "/api/v1/tests/test-0123456789abcdef0123456789abcdef/answer";
    let ok = || (PATH, 200, r#"{"ok":true}"#.to_string());
    let late = r#"{"error":{"code":"already_resolved","message":"over"}}"#;
    let (port, server) = fake_desktop_routes(vec![ok(), ok(), (PATH, 409, late.into())]);
    let (view, cx) = cx.add_window_view(ConversationView::new);
    view.update(cx, |view, cx| {
        view.composer.update(cx, |composer, _| {
            composer.endpoint = Some(DesktopApi::new(port, "k"));
        })
    });

    show(&view, run("asking"), true, cx);
    assert!(cx.debug_bounds("test-run-command").is_none(), "runs nothing");
    let mut local = run("asking");
    local["command"] = json!("PORT=41000 node server.js");
    show(&view, local, true, cx);
    assert!(cx.debug_bounds("test-run-command").is_some());
    click(cx, "test-run-start");

    show(&view, run("running"), true, cx);
    assert!(cx.debug_bounds("test-run-start").is_none(), "answered");
    assert!(cx.debug_bounds("test-run-stop").is_some());

    let mut needs = run("needs_person");
    needs["needs"] = json!("O site pediu um código por SMS");
    show(&view, needs, true, cx);
    click(cx, "test-run-done");
    assert!(cx.debug_bounds("test-run-error").is_none());
    click(cx, "test-run-stop");
    assert!(cx.debug_bounds("test-run-error").is_some(), "came too late");

    let sent: Vec<Value> = server
        .join()
        .unwrap()
        .iter()
        .map(|(_, body)| serde_json::from_str(body).unwrap())
        .collect();
    assert_eq!(
        sent,
        [
            json!({ "answer": "start" }),
            json!({ "answer": "done" }),
            json!({ "answer": "stop" })
        ]
    );
}

#[gpui::test]
fn a_code_goes_to_the_page_from_the_card(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    const PATH: &str = "/api/v1/tests/test-0123456789abcdef0123456789abcdef/code";
    let (port, server) = fake_desktop_routes(vec![
        (PATH, 500, r#"{"error":{"code":"internal","message":"x"}}"#.into()),
        (PATH, 200, r#"{"ok":true}"#.into()),
    ]);
    let (view, cx) = cx.add_window_view(ConversationView::new);
    view.update(cx, |view, cx| {
        view.composer.update(cx, |composer, _| {
            composer.endpoint = Some(DesktopApi::new(port, "k"));
        })
    });
    show(&view, run("needs_person"), true, cx);
    assert!(cx.debug_bounds("test-code-field").is_none(), "a CAPTCHA");
    let with = |code: &str| {
        let mut run = run("needs_person");
        run["needs"] = json!("Digite o código que chegou por SMS");
        run["code"] = json!(code);
        run
    };
    show(&view, with("asked"), true, cx);
    click(cx, "test-code-field");
    cx.simulate_input("12");
    click(cx, "test-code-use");
    click(cx, "test-code-field");
    cx.simulate_input("3 456");
    click(cx, "test-code-use");
    assert!(cx.debug_bounds("test-run-error").is_some());
    // It did not get there: what was typed is still there to send.
    click(cx, "test-code-use");
    assert!(cx.debug_bounds("test-run-error").is_none());
    show(&view, with("typing"), true, cx);
    assert!(cx.debug_bounds("test-code-typing").is_some());
    assert!(cx.debug_bounds("test-code-field").is_none());
    show(&view, with("refused"), true, cx);
    assert!(cx.debug_bounds("test-code-refused").is_some());
    let sent = server.join().unwrap();
    let bodies: Vec<&str> = sent.iter().map(|(_, body)| body.as_str()).collect();
    assert_eq!(bodies, [r#"{"code":"123456"}"#; 2]);
}

#[gpui::test]
fn a_finished_test_says_what_was_left_out_and_can_run_again(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    let (view, cx) = cx.add_window_view(ConversationView::new);
    show(&view, ended("failed", "failed", "O total veio sem o cupom"), true, cx);
    assert!(cx.debug_bounds("test-run-about").is_some());
    assert!(
        cx.debug_bounds("test-run-again").is_none(),
        "the agent is still on it"
    );
    assert!(cx.debug_bounds("test-run-shots").is_none(), "none was kept");
    show(&view, ended("failed", "failed", "O total veio sem o cupom"), false, cx);
    assert!(cx.debug_bounds("test-run-again").is_some());
    // Closed with no result: one quiet line, no card.
    show(&view, run("declined"), false, cx);
    assert!(cx.debug_bounds("test-run-card").is_none());
    assert!(cx.debug_bounds("test-run-closed").is_some());
}

#[gpui::test]
fn the_sign_in_dcc_does_is_a_line_of_the_test(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    let (view, cx) = cx.add_window_view(ConversationView::new);
    for (state, shows) in [
        ("person", false),
        ("ready", false),
        ("filling", true),
        ("entered", true),
        ("stopped", true),
        ("taken_over", true),
    ] {
        let mut running = run("running");
        running["signIn"] = json!(state);
        show(&view, running, true, cx);
        assert_eq!(cx.debug_bounds("test-run-sign-in").is_some(), shows, "{state}");
    }
}

#[gpui::test]
fn the_deploy_is_a_line_of_the_test_or_what_stopped_it(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    let (view, cx) = cx.add_window_view(ConversationView::new);
    for (state, shows) in [("none", false), ("waiting", true), ("ready", true)] {
        let mut running = run("running");
        running["deploy"] = json!({ "state": state, "waited": 48 });
        show(&view, running, true, cx);
        assert_eq!(cx.debug_bounds("test-run-deploy").is_some(), shows, "{state}");
    }
    show(&view, failed_deploy(), false, cx);
    click(cx, "test-run-deploy-open");
    assert_eq!(cx.opened_url().as_deref(), Some("https://vercel.com/loja/build/1"));
    assert!(cx.debug_bounds("test-run-again").is_some());
    let mut alone = run("asking");
    alone["unasked"] = json!(true);
    show(&view, alone, true, cx);
    assert!(cx.debug_bounds("test-run-unasked").is_some());
}

#[gpui::test]
fn a_result_goes_to_the_pull_request_only_after_the_ok(cx: &mut TestAppContext) {
    use super::test_proof::TestRequest;
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    const PATH: &str = "/api/v1/tests/test-0123456789abcdef0123456789abcdef/proof";
    let ok = |body: &str| (PATH, 200, body.to_string());
    let (port, server) = fake_desktop_routes(vec![
        ok(r#"{"number":1413,"repository":"loja/app","private":false}"#),
        ok("{}"),
        ok("{}"),
        ok("{}"),
        ok("{}"),
    ]);
    let (view, cx) = cx.add_window_view(ConversationView::new);
    view.update(cx, |view, cx| {
        view.composer.update(cx, |composer, _| {
            composer.endpoint = Some(DesktopApi::new(port, "k"));
        })
    });
    let request = |possible, number| TestRequest { possible, number };
    let passed = || ended("passed", "passed", "Pago");
    let with = |state: &str| {
        let mut run = passed();
        run["proof"] = json!({
            "state": state, "number": 1413, "url": "https://github.com/loja/app/pull/1413#c",
            "error": "Resource not accessible", "pick": { "shots": [2], "video": true, "language": "pt" },
        });
        run
    };
    show(&view, passed(), false, cx);
    assert!(cx.debug_bounds("test-proof-take").is_none(), "nowhere to go");
    view.update(cx, |view, cx| view.set_test_request(request(true, Some(1413)), cx));
    click(cx, "test-proof-take");
    assert!(cx.debug_bounds("test-proof-dialog").is_some());
    click(cx, "proof-cancel");
    assert!(cx.debug_bounds("test-proof-dialog").is_none(), "nothing went");
    // Nor for a test that could not run.
    show(&view, ended("blocked", "blocked", "Recusado"), false, cx);
    assert!(cx.debug_bounds("test-proof-take").is_none());

    show(&view, with("sent"), false, cx);
    click(cx, "test-proof-open");
    assert!(cx.opened_url().unwrap().ends_with("/pull/1413#c"));
    assert!(cx.debug_bounds("test-proof-take").is_none(), "once each");

    let mut changed = passed();
    changed["outdated"] = json!(true);
    show(&view, changed, false, cx);
    assert!(cx.debug_bounds("test-proof-row").is_some());
    assert!(cx.debug_bounds("test-proof-take").is_none());

    show(&view, with("failed"), false, cx);
    click(cx, "test-proof-text");
    show(&view, with("old_cli"), false, cx);
    click(cx, "test-proof-install");
    view.update(cx, |view, cx| view.set_test_request(request(true, None), cx));
    show(&view, with("waiting"), false, cx);
    click(cx, "test-proof-forget");
    show(&view, with("waiting"), false, cx);
    // The pull request opened: what waited goes, once.
    view.update(cx, |view, cx| {
        view.set_test_request(request(true, Some(1413)), cx);
        view.set_test_request(request(true, Some(1413)), cx);
    });
    cx.run_until_parked();

    let sent: Vec<Value> = server
        .join()
        .unwrap()
        .iter()
        .map(|(_, body)| serde_json::from_str(body).unwrap())
        .collect();
    let pick = json!({ "shots": [2], "video": true, "language": "pt" });
    let none = json!({ "shots": [], "video": false, "language": "pt" });
    assert_eq!(
        sent,
        [
            json!({ "sessionId": "s-1", "act": "look" }),
            json!({ "sessionId": "s-1", "act": "send", "pick": none }),
            json!({ "sessionId": "s-1", "act": "send", "pick": pick, "install": true }),
            json!({ "sessionId": "s-1", "act": "forget" }),
            json!({ "sessionId": "s-1", "act": "send", "pick": pick }),
        ]
    );
}

#[gpui::test]
fn what_is_confirmed_goes_as_it_was_shown(cx: &mut TestAppContext) {
    use super::test_proof::TestRequest;
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    const PATH: &str = "/api/v1/tests/test-0123456789abcdef0123456789abcdef/proof";
    let (port, server) = fake_desktop_routes(vec![
        (PATH, 200, r#"{"number":94,"repository":"loja/app","private":false}"#.into()),
        (PATH, 200, "{}".into()),
    ]);
    let (view, cx) = cx.add_window_view(ConversationView::new);
    view.update(cx, |view, cx| {
        view.composer.update(cx, |composer, _| {
            composer.endpoint = Some(DesktopApi::new(port, "k"));
        });
        let request = TestRequest {
            possible: true,
            number: Some(94),
        };
        view.set_test_request(request, cx);
    });
    show(&view, ended("failed", "failed", "Sem o cupom"), false, cx);
    click(cx, "test-proof-take");
    click(cx, "proof-confirm");
    assert!(cx.debug_bounds("test-proof-dialog").is_none());
    let sent = server.join().unwrap();
    let body: Value = serde_json::from_str(&sent[1].1).unwrap();
    assert_eq!(body["act"], "send");
    assert_eq!(body["pick"]["shots"], json!([]), "none is kept here");
}

fn failed_deploy() -> Value {
    let mut failed = run("blocked");
    failed["url"] = json!("");
    failed["deploy"] = json!({
        "state": "failed", "waited": 95, "note": "A Vercel parou na etapa de build.",
        "link": "https://vercel.com/loja/build/1",
    });
    failed
}

const ID_AWAY: &str = "test-fedcba9876543210fedcba9876543210";

/// A test whose pictures are on the machine that ran it.
fn on_machine() -> Value {
    let mut run = ended("passed", "passed", "Pedido 1048 como “Pago”");
    run["id"] = json!(ID_AWAY);
    run["browser"] = json!("Chrome");
    run["shots"] = json!(3);
    run["video"] = json!({ "state": "kept", "seconds": 22 });
    run
}

#[gpui::test]
fn a_machines_test_says_where_its_pictures_are(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    crate::data::task_place::TaskPlace::learn("w-files", Some("s-files"), "m-files");
    let (view, cx) = cx.add_window_view(ConversationView::new);
    show(&view, on_machine(), false, cx);
    assert!(cx.debug_bounds("test-run-files").is_none(), "this Mac's own, gone");
    view.update(cx, |view, cx| {
        let mut there = conversation(on_machine(), false);
        there.session_id = Some("s-files".into());
        view.apply(Rc::new(there), cx);
    });
    cx.run_until_parked();
    // Nobody answers in a test: it is said, and nothing is drawn empty.
    assert!(cx.debug_bounds("test-run-files").is_some());
    view.read_with(cx, |view, _| {
        assert_eq!(view.bringing(ID_AWAY), Some(Bringing::Away));
    });
}

#[test]
#[ignore = "renders with the GPU"]
fn test_card_picture() {
    use gpui::{AppContext, px, size};
    let out = std::env::var("DCC_TEST_CARD_PICTURE").expect("DCC_TEST_CARD_PICTURE");
    let mut cx = gpui::HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::assets::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx));
    let mut needs = run("needs_person");
    needs["needs"] = json!("O site pediu um código por SMS");
    let code = |state: &str| {
        let mut run = run("needs_person");
        run["needs"] = json!("Digite o código de seis números que chegou por SMS no telefone com final 4410");
        run["code"] = json!(state);
        run
    };
    // `DCC_APP_DATA_DIR`: a folder to draw pictures from, never the app's.
    let mut passed = ended("passed", "passed", "3 parcelas, pedido 1048 como “Pago”");
    if let Some(dir) = std::env::var_os("DCC_APP_DATA_DIR") {
        let folder = std::path::PathBuf::from(dir).join("test-shots").join(ID);
        std::fs::create_dir_all(&folder).unwrap();
        for number in 1..=4u8 {
            image::RgbImage::from_pixel(1280, 800, image::Rgb([60 * number, 140, 120]))
                .save(folder.join(format!("{number}.png")))
                .unwrap();
        }
        passed["shots"] = json!(4);
        std::fs::write(folder.join("video.mp4"), b"x").unwrap();
        image::RgbImage::from_pixel(1280, 800, image::Rgb([200, 205, 214]))
            .save(folder.join("video.png"))
            .unwrap();
        passed["video"] = json!({ "state": "kept", "seconds": 92 });
    }
    let mut entering = run("running");
    entering["signIn"] = json!("filling");
    let mut taken = run("running");
    taken["signIn"] = json!("taken_over");
    let mut alone = run("asking");
    alone["signIn"] = json!("ready");
    let mut local = run("asking");
    local["environment"] = json!("Local");
    local["url"] = json!("http://localhost:41000");
    local["command"] = json!("PORT=41000 yarn workspace @loja/checkout-integracao dev --host 127.0.0.1 --strictPort --mode homologacao");
    let mut preview = run("asking");
    preview["url"] = json!("");
    preview["unasked"] = json!(true);
    preview["signIn"] = json!("ready");
    let mut waiting = run("running");
    waiting["deploy"] = json!({ "state": "waiting" });
    let mut ready = run("running");
    ready["deploy"] = json!({ "state": "ready", "waited": 48 });
    let proof = |state: &str| {
        let mut run = passed.clone();
        run["proof"] = json!({
            "state": state, "number": 1413, "url": "https://github.com/loja/app/pull/1413",
            "error": if state == "failed" { "Resource not accessible by personal access token" } else { "" },
        });
        run
    };
    let mut changed = passed.clone();
    changed["outdated"] = json!(true);
    let mut unseen = ended("failed", "failed", "O botão “Finalizar compra” não respondeu");
    unseen["video"] = json!({ "state": "failed" });
    let states = [
        ("proof-sent", proof("sent"), false),
        ("proof-waiting", proof("waiting"), false),
        ("proof-old-cli", proof("old_cli"), false),
        ("proof-failed", proof("failed"), false),
        ("proof-outdated", changed, false),
        ("proof-no-video", unseen, false),
        ("dialog-private", passed.clone(), false),
        ("dialog-public", passed.clone(), false),
        ("asking", run("asking"), true),
        ("asking-preview", preview, true),
        ("deploy-waiting", waiting, true),
        ("deploy-ready", ready, true),
        ("deploy-failed", failed_deploy(), false),
        ("asking-local", local, true),
        ("running", run("running"), true),
        ("asking-alone", alone, true),
        ("entering", entering, true),
        ("taken-over", taken, true),
        ("needs", needs, true),
        ("needs-code", code("asked"), true),
        ("needs-code-typing", code("typing"), true),
        ("needs-code-refused", code("refused"), true),
        ("passed", passed, false),
        ("fixing", ended("failed", "failed", "O total veio sem o cupom"), true),
        ("blocked", ended("blocked", "blocked", "O cartão de teste foi recusado"), false),
        ("stopped", run("stopped"), false),
        ("machine-asking", run("asking"), true),
        ("machine-passed", ended("passed", "passed", "Pedido 1048 como “Pago”"), false),
        ("machine-bringing", on_machine(), false),
        ("machine-away", on_machine(), false),
    ];
    crate::data::task_place::TaskPlace::learn("w-1", Some("s-machine"), "m-card");
    for (theme, appearance, name) in [
        (ThemePreference::Light, WindowAppearance::Light, "light"),
        (ThemePreference::Dark, WindowAppearance::Dark, "dark"),
    ] {
        cx.update(|cx| cx.set_global(Theme::new(theme, appearance)));
        for (what, run, open) in &states {
            let window = cx
                .open_window(size(px(620.0), px(560.0)), |window, cx| {
                    let view = cx.new(|cx| ConversationView::new(window, cx));
                    view.update(cx, |view, cx| {
                        view.task_id = Some("w-1".into());
                        view.loading = false;
                        let mut shown = conversation(run.clone(), *open);
                        if what.starts_with("machine-") {
                            shown.session_id = Some("s-machine".into());
                            view.show_bringing(ID_AWAY, match *what {
                                "machine-away" => Bringing::Away,
                                _ => Bringing::Now,
                            });
                        }
                        view.apply(Rc::new(shown), cx);
                        // Waiting ones have none yet: nothing is sent here.
                        view.show_proof(what.strip_prefix("dialog-"), *what != "proof-waiting", cx);
                    });
                    view
                })
                .unwrap();
            cx.run_until_parked();
            let picture = cx.capture_screenshot(window.into()).unwrap();
            picture.save(format!("{out}-{name}-{what}.png")).unwrap();
        }
    }
}
