//! `dcc_computer_request_control` with `apps`: an app the task already has
//! approved needs no card; a new one asks the person again.

use std::sync::Arc;
use std::time::Duration;

use super::tests::{next_pending_request, FakeNative};
use super::*;

const EDITOR: &str = "com.example.Editor";
const CHROME: &str = "com.google.Chrome";

fn two_apps() -> Arc<FakeNative> {
    let native = FakeNative::with_target();
    let mut chrome = native.targets.lock().unwrap()[0].clone();
    chrome.bundle_id = CHROME.into();
    chrome.name = "Google Chrome".into();
    chrome.pid = 43;
    chrome.window_id = 8;
    native.targets.lock().unwrap().push(chrome);
    Arc::new(native)
}

fn apps(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| name.to_string()).collect()
}

/// Asks with `named` and returns without waiting for a card: `None` when a
/// card was shown instead. A reused approval says the person was not asked.
async fn ask_without_card(
    state: &ComputerUseState,
    lease: &str,
    named: &[&str],
) -> Option<Result<ComputerUseStatus, String>> {
    let named = apps(named);
    let answer = tokio::time::timeout(
        Duration::from_millis(500),
        state.request_control_for_apps(
            "session",
            "workspace",
            "provider",
            lease,
            "go",
            Some(&named),
        ),
    )
    .await
    .ok()?;
    Some(answer.map(|(status, asked)| {
        assert!(!asked, "reused without asking");
        status
    }))
}

/// The task approved for the Editor through the card.
async fn approved_for_editor(native: Arc<FakeNative>) -> ComputerUseState {
    let state = ComputerUseState::with_native(native);
    state.record_projection("session", "lease");
    let waiting = {
        let state = state.clone();
        tokio::spawn(async move {
            state
                .request_control("session", "workspace", "provider", "lease", "edit")
                .await
        })
    };
    let request = next_pending_request(&state).await;
    assert!(request.requested_apps.is_empty());
    state
        .respond_control_request(&request.request_id, true, &apps(&[EDITOR]))
        .await
        .unwrap();
    assert!(waiting.await.unwrap().unwrap().grant.armed);
    state
}

#[tokio::test]
async fn an_app_already_approved_needs_no_card() {
    let state = approved_for_editor(two_apps()).await;

    // Armed: by name or bundle id, either case.
    for named in [&["Editor"][..], &[EDITOR], &["editor.app"]] {
        let status = ask_without_card(&state, "lease", named)
            .await
            .expect("no card")
            .unwrap();
        assert_eq!(status.grant.allowed_bundle_ids, vec![EDITOR.to_string()]);
    }

    // The grant lapsed (new runtime for the task): re-armed, no card.
    state.grants.lock().unwrap().remove("session");
    state.record_projection("session", "lease-2");
    let status = ask_without_card(&state, "lease-2", &["Editor"])
        .await
        .expect("no card")
        .unwrap();
    assert!(status.grant.armed);
    assert_eq!(status.grant.allowed_bundle_ids, vec![EDITOR.to_string()]);
    assert!(state.pending_control_requests().requests.is_empty());
}

#[tokio::test]
async fn a_new_app_asks_again_with_it_chosen() {
    let state = approved_for_editor(two_apps()).await;
    let waiting = {
        let state = state.clone();
        tokio::spawn(async move {
            let named = apps(&["Google Chrome"]);
            state
                .request_control_for_apps(
                    "session",
                    "workspace",
                    "provider",
                    "lease",
                    "read the PR in Chrome",
                    Some(&named),
                )
                .await
        })
    };
    let request = next_pending_request(&state).await;
    assert_eq!(request.reason, "read the PR in Chrome");
    assert_eq!(request.requested_apps, apps(&[EDITOR, "Google Chrome"]));
    // While the card waits the Editor stays allowed, and nothing more.
    assert_eq!(
        state.grant_status(Some("session")).allowed_bundle_ids,
        vec![EDITOR.to_string()]
    );

    state
        .respond_control_request(&request.request_id, true, &apps(&[EDITOR, CHROME]))
        .await
        .unwrap();
    let (status, asked) = waiting.await.unwrap().unwrap();
    assert!(asked, "the person was asked");
    let mut allowed = status.grant.allowed_bundle_ids;
    allowed.sort();
    assert_eq!(allowed, apps(&[EDITOR, CHROME]));

    // Now Chrome is part of the task's approval.
    state.grants.lock().unwrap().remove("session");
    let status = ask_without_card(&state, "lease", &[CHROME])
        .await
        .expect("no card")
        .unwrap();
    assert!(status
        .grant
        .allowed_bundle_ids
        .contains(&CHROME.to_string()));
}

#[tokio::test]
async fn a_denied_new_app_keeps_the_old_approval() {
    let state = approved_for_editor(two_apps()).await;
    let waiting = {
        let state = state.clone();
        tokio::spawn(async move {
            let named = apps(&[CHROME]);
            state
                .request_control_for_apps(
                    "session",
                    "workspace",
                    "provider",
                    "lease",
                    "go",
                    Some(&named),
                )
                .await
        })
    };
    let request = next_pending_request(&state).await;
    state
        .respond_control_request(&request.request_id, false, &[])
        .await
        .unwrap();
    assert!(waiting.await.unwrap().is_err());
    assert_eq!(
        state.grant_status(Some("session")).allowed_bundle_ids,
        vec![EDITOR.to_string()]
    );
    assert_eq!(
        state.task_approved_apps.lock().unwrap().get("session"),
        Some(&vec![EDITOR.to_string()])
    );
}

#[tokio::test]
async fn a_first_request_naming_apps_starts_the_card_at_them() {
    let state = ComputerUseState::with_native(two_apps());
    state.record_projection("session", "lease");
    let waiting = {
        let state = state.clone();
        tokio::spawn(async move {
            let named = apps(&["Google Chrome"]);
            state
                .request_control_for_apps(
                    "session",
                    "workspace",
                    "provider",
                    "lease",
                    "go",
                    Some(&named),
                )
                .await
        })
    };
    let request = next_pending_request(&state).await;
    assert_eq!(request.requested_apps, apps(&["Google Chrome"]));
    state
        .respond_control_request(&request.request_id, false, &[])
        .await
        .unwrap();
    assert!(waiting.await.unwrap().is_err());
}

#[tokio::test]
async fn bad_app_names_are_refused_without_a_card() {
    let state = approved_for_editor(two_apps()).await;
    let error = ask_without_card(&state, "lease", &["  "])
        .await
        .expect("no card")
        .unwrap_err();
    assert!(error.contains("apps"));
    assert!(state.pending_control_requests().requests.is_empty());
}
