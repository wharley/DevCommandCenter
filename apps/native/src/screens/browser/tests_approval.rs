//! The agents' Browser opens with a fake desktop: the card for a request,
//! "Abrir e permitir" answering it and asking the shell to open it, an
//! approval from a phone opening once, a preapproved request on screen
//! opening without a card, and the lifecycle confirmed; a consequential
//! click asks on the same card, never answers itself and opens nothing.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{Entity, TestAppContext, VisualTestContext, WindowAppearance, px, size};

use super::approval::{ApprovalEvent, BrowserApprovals};
use crate::data::browser_opens::{OpenRequest, OpensEvent};
use crate::data::desktop_api::DesktopApi;
use crate::test_support::fake_desktop_routes;
use crate::theme::{Theme, ThemePreference};

fn request(id: &str, session: &str, preapproved: bool) -> OpenRequest {
    OpenRequest {
        request_id: id.into(),
        workspace_id: "w-1".into(),
        session_id: session.into(),
        provider_id: "claude".into(),
        url: "https://example.com/plans".into(),
        reason: "Conferir a página de planos".into(),
        expires_at_ms: u64::MAX / 2,
        preapproved,
        ..OpenRequest::default()
    }
}

fn host(
    cx: &mut TestAppContext,
    port: u16,
) -> (
    Entity<BrowserApprovals>,
    &mut VisualTestContext,
    Rc<RefCell<Vec<String>>>,
) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
    });
    let (approvals, cx) = cx.add_window_view(|_, cx| {
        let mut approvals =
            BrowserApprovals::new(None, Rc::new(|_, _| Some("Ajustar planos".into())), cx);
        approvals.set_api(DesktopApi::new(port, "k"));
        approvals
    });
    cx.simulate_resize(size(px(900.0), px(700.0)));
    let opened: Rc<RefCell<Vec<String>>> = Rc::default();
    let sink = opened.clone();
    cx.update(|_, cx| {
        cx.subscribe(&approvals, move |_, event: &ApprovalEvent, _| {
            sink.borrow_mut().push(match event {
                ApprovalEvent::Open(request) => request.request_id.clone(),
                ApprovalEvent::Show(request) => format!("show {}", request.request_id),
            });
        })
        .detach();
    });
    (approvals, cx, opened)
}

#[gpui::test]
fn the_card_answers_and_the_shell_opens_what_was_allowed(cx: &mut TestAppContext) {
    let (port, server) = fake_desktop_routes(vec![
        ("/api/v1/browser/bridge/opens/r-1/allow", 200, "{}".into()),
        ("/api/v1/browser/bridge/opens/r-3/allow", 200, "{}".into()),
        ("/api/v1/browser/bridge/opens/r-4/allow", 200, "{}".into()),
        (
            "/api/v1/browser/bridge/opens/r-1/opened",
            200,
            r#"{"status":"approved"}"#.into(),
        ),
    ]);
    let (approvals, cx, opened) = host(cx, port);
    let apply = |cx: &mut VisualTestContext, event: OpensEvent| {
        cx.update(|_, cx| approvals.update(cx, |approvals, cx| approvals.apply(event, cx)));
        cx.run_until_parked();
    };
    apply(cx, OpensEvent::Waiting(vec![request("r-1", "s-1", false)]));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert!(cx.debug_bounds("browser-approval").is_some(), "the card");
    let allow = cx
        .debug_bounds("browser-approval-allow")
        .expect("Abrir e permitir");
    cx.simulate_click(allow.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(*opened.borrow(), ["r-1"]);
    // The desktop no longer lists it: the card is gone.
    apply(cx, OpensEvent::Waiting(Vec::new()));
    assert!(cx.update(|_, cx| approvals.read(cx).busy.is_none()));
    // A phone allowed one: it opens once, however often it is heard.
    apply(cx, OpensEvent::Approved(request("r-2", "s-1", false)));
    apply(cx, OpensEvent::Approved(request("r-2", "s-1", false)));
    assert_eq!(*opened.borrow(), ["r-1", "r-2"]);
    // Preapproved on the conversation on screen: no card, it opens.
    cx.update(|_, cx| {
        approvals.update(cx, |approvals, cx| {
            approvals.set_visible_session(Some("s-9".into()), cx)
        })
    });
    apply(cx, OpensEvent::Waiting(vec![request("r-3", "s-9", true)]));
    assert_eq!(*opened.borrow(), ["r-1", "r-2", "r-3"]);
    // An allowed test asks nothing more, wherever the person is; any other
    // page of a task out of sight still asks.
    let mut test = request("r-4", "s-1", true);
    test.test_profile = "p-1".into();
    apply(cx, OpensEvent::Waiting(vec![test]));
    assert_eq!(*opened.borrow(), ["r-1", "r-2", "r-3", "r-4"]);
    apply(cx, OpensEvent::Waiting(vec![request("r-5", "s-1", true)]));
    assert_eq!(opened.borrow().len(), 4);
    // The Browser opened r-1 on lifecycle 41.
    cx.update(|_, cx| {
        approvals.update(cx, |approvals, cx| {
            approvals.confirm(request("r-1", "s-1", false), 41, cx)
        })
    });
    cx.run_until_parked();
    let requests = server.join().unwrap();
    let allow: serde_json::Value = serde_json::from_str(&requests[0].1).unwrap();
    assert_eq!(allow["workspaceId"], "w-1");
    assert_eq!(allow["sessionId"], "s-1");
    let ack: serde_json::Value = serde_json::from_str(&requests[3].1).unwrap();
    assert_eq!(ack["lifecycleToken"], 41);
}

#[gpui::test]
fn a_machines_request_names_it_and_is_answered_there(cx: &mut TestAppContext) {
    let (port, server) = fake_desktop_routes(vec![
        (
            "/api/v1/mobile/agent-requests/r-1/respond",
            200,
            "{}".into(),
        ),
        (
            "/api/v1/mobile/agent-requests/bc-1/respond",
            200,
            "{}".into(),
        ),
    ]);
    let (approvals, cx, opened) = host(cx, port);
    let on_machine = |request: OpenRequest| OpenRequest {
        machine: "Servidor de homologação do time de integrações".into(),
        machine_id: "m-1".into(),
        ..request
    };
    let apply = |cx: &mut VisualTestContext, event: OpensEvent| {
        cx.update(|_, cx| approvals.update(cx, |approvals, cx| approvals.apply(event, cx)));
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    };
    let allow = |cx: &mut VisualTestContext| {
        let button = cx
            .debug_bounds("browser-approval-allow")
            .expect("the button");
        cx.simulate_click(button.center(), gpui::Modifiers::none());
        cx.run_until_parked();
    };
    let asked = on_machine(request("r-1", "s-1", false));
    apply(cx, OpensEvent::Waiting(vec![asked.clone()]));
    let (card, name) = (
        cx.debug_bounds("browser-approval").expect("the card"),
        cx.debug_bounds("browser-approval-machine")
            .expect("Roda em"),
    );
    assert!(name.right() <= card.right(), "a long name stays inside");
    allow(cx);
    // Allowed here: the shell goes to it, once, however the machine says so.
    apply(cx, OpensEvent::Waiting(Vec::new()));
    apply(cx, OpensEvent::MachineOpened(asked));
    // One the machine opened by itself.
    apply(
        cx,
        OpensEvent::MachineOpened(on_machine(request("r-2", "s-1", true))),
    );
    assert_eq!(*opened.borrow(), ["r-1", "show r-2"]);
    // A consequential click there: answered there too, opening nothing.
    apply(
        cx,
        OpensEvent::Waiting(vec![on_machine(OpenRequest {
            kind: "click".into(),
            label: "Finalizar compra".into(),
            ..request("bc-1", "s-1", false)
        })]),
    );
    assert!(cx.debug_bounds("browser-approval-machine").is_some());
    allow(cx);
    assert_eq!(opened.borrow().len(), 2);
    let answers = server.join().unwrap();
    assert_eq!(answers.len(), 2);
    for (_, body) in answers {
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["allow"], true);
    }
}

#[gpui::test]
fn a_consequential_click_asks_on_the_card_and_opens_nothing(cx: &mut TestAppContext) {
    let (port, server) = fake_desktop_routes(vec![(
        "/api/v1/browser/bridge/clicks/bc-1/allow",
        200,
        "{}".into(),
    )]);
    let (approvals, cx, opened) = host(cx, port);
    let click = OpenRequest {
        kind: "click".into(),
        label: "Finalizar compra".into(),
        url: "https://loja.test/carrinho".into(),
        // Even a task allowed before, on screen, asks for this click.
        ..request("bc-1", "s-1", true)
    };
    cx.update(|_, cx| {
        approvals.update(cx, |approvals, cx| {
            approvals.set_visible_session(Some("s-1".into()), cx);
            approvals.apply(OpensEvent::Waiting(vec![click]), cx)
        })
    });
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert!(cx.debug_bounds("browser-approval").is_some(), "the card");
    let allow = cx
        .debug_bounds("browser-approval-allow")
        .expect("Permitir clique");
    cx.simulate_click(allow.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(opened.borrow().is_empty(), "a click opens no Browser");
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 1);
    let answer: serde_json::Value = serde_json::from_str(&requests[0].1).unwrap();
    assert_eq!(answer["sessionId"], "s-1");
}

/// A machine that wants this Mac's simulator: a card of its own, answered
/// through the shared route, and nothing opens after it.
#[gpui::test]
fn a_machine_asks_for_this_macs_simulator(cx: &mut TestAppContext) {
    let (port, desktop) = fake_desktop_routes(vec![(
        "/api/v1/mobile/agent-requests/sim-1/respond",
        200,
        "{}".into(),
    )]);
    let (approvals, cx, opened) = host(cx, port);
    let asked = OpenRequest {
        kind: "simulator".into(),
        machine: "Servidor de homologação São Paulo 02 (reserva)".into(),
        simulator: "iPhone 17 Pro · iOS 26.5".into(),
        url: String::new(),
        // Full access opens pages by itself, never this.
        ..request("sim-1", "s-1", true)
    };
    approvals.update(cx, |approvals, cx| {
        approvals.set_visible_session(Some("s-1".into()), cx);
        approvals.apply(OpensEvent::Waiting(vec![asked]), cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("browser-approval").is_none());
    let card = cx.debug_bounds("simulator-approval").expect("the card");
    assert!(card.size.width <= px(500.0));
    approvals.update(cx, |approvals, cx| approvals.decide(true, cx));
    cx.run_until_parked();
    let seen = desktop.join().unwrap();
    assert_eq!(
        seen[0].0,
        "POST /api/v1/mobile/agent-requests/sim-1/respond"
    );
    assert!(seen[0].1.contains("true"));
    assert!(opened.borrow().is_empty());
}

#[gpui::test]
fn a_machines_task_asks_to_open_here_and_the_desktop_says_when(cx: &mut TestAppContext) {
    let (port, server) = fake_desktop_routes(vec![(
        "/api/v1/mobile/agent-requests/bl-1/respond",
        200,
        "{}".into(),
    )]);
    let (approvals, cx, opened) = host(cx, port);
    let lent = |preapproved| OpenRequest {
        kind: "lend".into(),
        machine: "Servidor".into(),
        machine_id: "m-1".into(),
        here: true,
        ..request("bl-1", "s-1", preapproved)
    };
    let apply = |cx: &mut VisualTestContext, event: OpensEvent| {
        cx.update(|_, cx| approvals.update(cx, |approvals, cx| approvals.apply(event, cx)));
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    };
    apply(cx, OpensEvent::Waiting(vec![lent(false)]));
    assert!(cx.debug_bounds("browser-approval-machine").is_some());
    let button = cx.debug_bounds("browser-approval-allow").expect("the card");
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(opened.borrow().is_empty(), "its ports come first");
    apply(cx, OpensEvent::Waiting(Vec::new()));
    apply(cx, OpensEvent::Approved(lent(false)));
    assert_eq!(*opened.borrow(), ["bl-1"]);
    let answers = server.join().unwrap();
    let body: serde_json::Value = serde_json::from_str(&answers[0].1).unwrap();
    assert_eq!(body["allow"], true);
}
