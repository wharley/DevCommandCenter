use std::sync::atomic::{AtomicUsize, Ordering};

use gpui::TestAppContext;

use super::*;

/// Runs the app until `done` holds; the fake server answers from its own
/// thread, so this waits for it in small steps.
fn settle(cx: &mut TestAppContext, hub: &Entity<LspHub>, done: impl Fn(&LspHub) -> bool) {
    for _ in 0..400 {
        cx.run_until_parked();
        if hub.read_with(cx, |hub, _| done(hub)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the hub never settled");
}

fn fake_launcher(launches: Arc<AtomicUsize>) -> Launcher {
    Arc::new(move |_, _, on_event| {
        launches.fetch_add(1, Ordering::SeqCst);
        let (connection, _) = dcc_infra::lsp::fake::connect(move |event| on_event(event));
        Ok(Some((connection, "fake-ls".to_string())))
    })
}

fn errors(hub: &LspHub, root: &str, path: &str) -> Option<usize> {
    hub.diagnostics(root, path).map(|(items, _)| items.len())
}

#[gpui::test]
fn a_file_starts_its_server_and_its_errors_follow_the_text(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let launches = Arc::new(AtomicUsize::new(0));
    let hub = cx.update(|cx| {
        install_hub(
            fake_launcher(launches.clone()),
            Duration::from_millis(50),
            cx,
        )
    });
    // Not a language with a server: nothing starts.
    hub.update(cx, |hub, cx| hub.open("/w", "README.md", "x", cx));
    assert_eq!(hub.read_with(cx, |hub, _| hub.running()), 0);

    hub.update(cx, |hub, cx| hub.open("/w", "src/a.rs", "let x = 1;\n", cx));
    settle(cx, &hub, |hub| {
        hub.state("/w", Language::Rust).map(|s| s.0) == Some(ServerState::Ready)
            && errors(hub, "/w", "src/a.rs") == Some(1)
    });
    assert_eq!(
        hub.read_with(cx, |hub, _| hub.state("/w", Language::Rust).unwrap().1),
        "fake-ls"
    );
    // A second file of the language shares the server.
    hub.update(cx, |hub, cx| hub.open("/w", "src/b.rs", "x x\n", cx));
    settle(cx, &hub, |hub| errors(hub, "/w", "src/b.rs") == Some(2));
    assert_eq!(launches.load(Ordering::SeqCst), 1);

    hub.update(cx, |hub, _| hub.change("/w", "src/a.rs", "fine\n"));
    settle(cx, &hub, |hub| errors(hub, "/w", "src/a.rs") == Some(0));

    // Both closed: it stops after the pause.
    hub.update(cx, |hub, cx| {
        hub.close("/w", "src/a.rs", cx);
        hub.close("/w", "src/b.rs", cx);
    });
    assert_eq!(hub.read_with(cx, |hub, _| hub.running()), 1);
    cx.executor().advance_clock(Duration::from_millis(60));
    settle(cx, &hub, |hub| hub.running() == 0);
}

#[gpui::test]
fn no_server_on_the_machine_says_so(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let hub = cx.update(|cx| install_hub(Arc::new(|_, _, _| Ok(None)), IDLE, cx));
    hub.update(cx, |hub, cx| {
        hub.open("/w", "main.go", "package main\n", cx)
    });
    settle(cx, &hub, |hub| {
        hub.state("/w", Language::Go).map(|s| s.0) == Some(ServerState::Missing)
    });
    assert_eq!(hub.read_with(cx, |hub, _| hub.running()), 0);
}

#[gpui::test]
fn a_server_that_keeps_dying_restarts_once_then_waits(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let launches = Arc::new(AtomicUsize::new(0));
    let counted = launches.clone();
    // Its output ends at once: the handshake never answers.
    let launcher: Launcher = Arc::new(move |_, _, on_event| {
        counted.fetch_add(1, Ordering::SeqCst);
        let connection =
            Connection::from_streams(std::io::empty(), std::io::sink(), move |e| on_event(e));
        Ok(Some((connection, "broken-ls".to_string())))
    });
    let hub = cx.update(|cx| install_hub(launcher, IDLE, cx));
    hub.update(cx, |hub, cx| hub.open("/w", "a.py", "x = 1\n", cx));
    settle(cx, &hub, |hub| {
        hub.state("/w", Language::Python).map(|s| s.0) == Some(ServerState::Crashed)
    });
    assert_eq!(launches.load(Ordering::SeqCst), 2);
    assert!(
        hub.read_with(cx, |hub, _| hub.log("/w", Language::Python))
            .contains("broken-ls")
    );
    // "Reiniciar" tries again.
    hub.update(cx, |hub, cx| hub.restart("/w", Language::Python, cx));
    settle(cx, &hub, |_| launches.load(Ordering::SeqCst) >= 3);
}

#[gpui::test]
fn only_two_rust_servers_run_and_an_idle_one_makes_room(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let launches = Arc::new(AtomicUsize::new(0));
    let hub = cx.update(|cx| install_hub(fake_launcher(launches.clone()), IDLE, cx));
    let ready = |root: &'static str| {
        move |hub: &LspHub| hub.state(root, Language::Rust).map(|s| s.0) == Some(ServerState::Ready)
    };
    hub.update(cx, |hub, cx| hub.open("/one", "a.rs", "", cx));
    settle(cx, &hub, ready("/one"));
    hub.update(cx, |hub, cx| hub.open("/two", "a.rs", "", cx));
    settle(cx, &hub, ready("/two"));
    hub.update(cx, |hub, cx| hub.open("/three", "a.rs", "", cx));
    settle(cx, &hub, |hub| {
        hub.state("/three", Language::Rust).map(|s| s.0) == Some(ServerState::Limit)
    });
    // Another language still has room.
    hub.update(cx, |hub, cx| hub.open("/one", "a.ts", "", cx));
    settle(cx, &hub, |hub| {
        hub.state("/one", Language::TypeScript).map(|s| s.0) == Some(ServerState::Ready)
    });
    // The first checkout's Rust file closes: the third takes its place.
    hub.update(cx, |hub, cx| hub.close("/one", "a.rs", cx));
    hub.update(cx, |hub, cx| hub.open("/three", "b.rs", "", cx));
    settle(cx, &hub, ready("/three"));
    let gone = hub.read_with(cx, |hub, _| hub.state("/one", Language::Rust));
    assert_eq!(gone, None);
    assert_eq!(hub.read_with(cx, |hub, _| hub.running()), 3);
}
