//! A task on another machine picks among the machine's agents, as the
//! machine's own sign-in, with nothing of this computer's over them.

use std::sync::Arc;

use gpui::TestAppContext;
use serde_json::json;

use super::machine_scope::{MachineAccounts, MachineRead, read_machine};
use super::tests::{catalog, open, session};
use crate::data::desktop_api::DesktopApi;
use crate::test_support::fake_desktop_routes;

#[test]
fn a_machines_catalog_comes_with_who_its_agents_run_as() {
    let mut providers = catalog();
    providers[0].capabilities.supports_accounts = true;
    let routes = vec![
        (
            "/api/v1/machines/m-1/proxy/api/v1/mobile/catalog?own=1",
            200,
            json!({ "providers": providers, "repositories": [], "workspaces": [] }).to_string(),
        ),
        (
            "/api/v1/machines/m-1/proxy/api/v1/provider-accounts/status",
            200,
            json!({ "status": { "loggedIn": true, "email": "dcc@vps.dev", "plan": "max" } })
                .to_string(),
        ),
        (
            "/api/v1/machines",
            200,
            json!({ "machines": [{ "id": "m-1", "name": "VPS Hostinger" }], "thisComputer": "" })
                .to_string(),
        ),
    ];
    let (port, server) = fake_desktop_routes(routes);
    let local = DesktopApi::new(port, "k");
    let (read, accounts) = read_machine(&local.on_machine("m-1"), Some(&local)).unwrap();
    let seen = server.join().unwrap();
    assert_eq!(read.len(), 2, "the machine's list, as it sent it");
    assert_eq!(accounts.name.as_deref(), Some("VPS Hostinger"));
    assert_eq!(
        accounts.who.get("claude_code").map(String::as_str),
        Some("dcc@vps.dev · max")
    );
    // Codex has no accounts: only Claude Code is asked.
    assert_eq!(seen.len(), 3, "{seen:?}");
}

#[gpui::test]
fn a_task_on_a_machine_shows_the_machines_sign_in_not_this_computers(cx: &mut TestAppContext) {
    let dead = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let (composer, cx) = open(cx);
    composer.update_in(cx, |composer, _, cx| {
        let local = DesktopApi::new(dead, "k");
        composer.set_endpoint(Some(local.on_machine("m-1")), cx);
        assert_eq!(composer.machine(), Some("m-1"));
        assert!(
            composer
                .catalog
                .as_ref()
                .is_some_and(|list| list.is_empty()),
            "not this computer's list meanwhile"
        );
        assert_eq!(composer.machine_accounts.read, MachineRead::Reading);
        // It says it is reading the machine instead of staying shut.
        assert!(super::accounts::account_strip(composer, cx).is_some());
        let mut providers = catalog();
        providers[0].capabilities.supports_accounts = true;
        composer.catalog = Some(Arc::new(providers.clone()));
        composer.machine_accounts = MachineAccounts {
            name: Some("VPS Hostinger".into()),
            who: [("claude_code".to_string(), "dcc@vps.dev · max".to_string())].into(),
            read: MachineRead::Read,
        };
        assert_eq!(
            super::machine_scope::hidden_line(composer, 6).as_deref(),
            Some("6 agentes não estão prontos em VPS Hostinger · veja em Máquinas")
        );
        composer.set_session(session("a"), cx);
        composer.picker.tab = "claude_code".into();
        assert!(super::accounts::account_strip(composer, cx).is_some());
        assert_eq!(composer.shown_account_label(), None);
        assert_eq!(
            composer.runtime_with_account(&providers[0]).account_id,
            None
        );
        assert!(super::account_usage::account_usage_strip(composer, cx).is_none());

        // Back to a task of this computer: the machine's sign-in goes.
        composer.set_endpoint(None, cx);
        assert_eq!(composer.machine(), None);
        assert_eq!(composer.machine_accounts, MachineAccounts::default());
    });
}
