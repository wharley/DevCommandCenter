//! The reviewer's reading guide on a large pull request, against a fake
//! desktop: the review leaves it, the list follows its stops and opens on
//! the first point, J and K and "Próxima" walk it, "Lista" goes back to the
//! forge's order, it is kept with the pull request, and the summary's
//! "Ler no Código" opens it.

use std::sync::Arc;

use gpui::{Modifiers, TestAppContext, VisualTestContext, WindowAppearance, px, size};
use serde_json::json;

use super::agent_tests::{provider, reviewer};
use crate::data::desktop_api::DesktopApi;
use crate::screens::pr_hub::PrHub;
use crate::screens::pr_hub::code::Tab;
use crate::screens::pr_hub::tests::item;
use crate::theme::{Theme, ThemePreference};

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let bounds = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("{id} is on screen"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

fn current(hub: &gpui::Entity<PrHub>, cx: &mut VisualTestContext) -> Option<String> {
    hub.read_with(cx, |hub, _| hub.review.path.clone())
}

#[gpui::test]
fn a_large_pull_request_reads_in_the_reviewers_order(cx: &mut TestAppContext) {
    use crate::test_support::fake_desktop_routes;
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
    });
    let list = json!({ "items": [item("pr-guide", 7, "Many files", true, false)], "warnings": [] })
        .to_string();
    let files: Vec<_> = (0..9)
        .map(|n| {
            json!({ "path": format!("src/f{n}.rs"), "status": "modified", "additions": 1,
                "deletions": 1, "patch": "@@ -1,2 +1,2 @@\n keep\n-old\n+new" })
        })
        .collect();
    let detail = json!({
        "body": null, "comments": [], "checks": [], "files": files, "inlineComments": [],
        "reviewCapabilities": { "inlineComments": true, "approve": true, "requestChanges": true,
            "replyToThreads": true, "resolveThreads": true },
    })
    .to_string();
    let answer = json!({
        "verdict": "approve", "summary": "Pode aprovar.", "comments": [],
        "guide": [
            { "title": "O formato", "summary": "Antes e depois.",
              "attention": { "kind": "contract", "note": "Linhas antigas leem vazio." },
              "files": ["src/f3.rs", "src/f1.rs"],
              "points": [{ "path": "src/f1.rs", "line": 2, "side": "right", "note": "Por que ?? []" }] },
            { "title": "A tela", "summary": "", "attention": null,
              "files": ["src/f0.rs", "src/f2.rs", "src/f4.rs"], "points": [] },
            { "title": "Os testes", "summary": "", "attention": null,
              "files": ["src/f5.rs", "src/f6.rs"], "points": [] }
        ]
    })
    .to_string();
    let review = json!({ "response": answer }).to_string();
    let (port, _desktop) = fake_desktop_routes(vec![
        ("/api/v1/pull-request-hub/list", 200, list),
        ("/api/v1/pull-request-hub/detail", 200, detail.clone()),
        ("/api/v1/pull-request-hub/detail", 200, detail),
        ("/api/v1/pull-request-hub/review-agent", 200, review),
    ]);
    let (hub, cx) = cx.add_window_view(PrHub::new);
    cx.simulate_resize(size(px(1400.0), px(900.0)));
    hub.update(cx, |hub, cx| {
        hub.api = Some(DesktopApi::new(port, "k"));
        hub.set_sources(
            Some(reviewer()),
            Arc::new(vec![provider("codex", true)]),
            (Some("codex".into()), Some("gpt".into())),
            cx,
        );
        hub.refresh(cx);
    });
    cx.run_until_parked();
    hub.update(cx, |hub, cx| hub.set_tab(Tab::Code, cx));
    cx.run_until_parked();
    // Before the review: the forge's list, no guide.
    assert!(cx.debug_bounds("pr-file-8").is_some());
    assert!(cx.debug_bounds("pr-guide-stop-0").is_none());
    click(cx, "pr-review-agent");
    click(cx, "pr-review-generate");

    // The list is the guide: three stops and what none placed, the review
    // open on the first stop's point, its line marked.
    for id in [
        "pr-guide-stop-0",
        "pr-guide-stop-1",
        "pr-guide-stop-2",
        "pr-guide-rest",
    ] {
        assert!(cx.debug_bounds(id).is_some(), "{id}");
    }
    assert!(cx.debug_bounds("pr-guide-stale").is_none());
    assert_eq!(current(&hub, cx).as_deref(), Some("src/f1.rs"));
    assert!(cx.debug_bounds("pr-guide-stop").is_some());
    assert!(cx.debug_bounds("pr-guide-attention").is_some());
    assert!(
        cx.debug_bounds("pr-guide-point-src/f1.rs:right:2")
            .is_some()
    );
    // The open stop shows its files; the closed one does not.
    assert!(cx.debug_bounds("pr-file-3").is_some());
    assert!(cx.debug_bounds("pr-file-0").is_none());
    let title = |hub: &gpui::Entity<PrHub>, cx: &mut VisualTestContext| {
        hub.update(cx, |hub, cx| {
            let detail = hub.code_now(cx).unwrap();
            hub.list_title(&detail, cx).to_string()
        })
    };
    assert_eq!(title(&hub, cx), "Roteiro · 0 de 3 lidas");

    // Seeing both of its files closes the stop.
    hub.update(cx, |hub, cx| {
        let detail = hub.code_now(cx).unwrap();
        for path in ["src/f3.rs", "src/f1.rs"] {
            let file = detail.files.iter().find(|file| file.path == path).unwrap();
            hub.toggle_viewed(file, cx);
        }
    });
    cx.run_until_parked();
    assert_eq!(title(&hub, cx), "Roteiro · 1 de 3 lidas");

    // A stop's row opens it; J and K walk the stops; "Próxima" too.
    click(cx, "pr-guide-stop-1");
    assert_eq!(current(&hub, cx).as_deref(), Some("src/f0.rs"));
    cx.simulate_keystrokes("j");
    assert_eq!(current(&hub, cx).as_deref(), Some("src/f5.rs"));
    assert!(cx.debug_bounds("pr-guide-next-stop").is_none());
    cx.simulate_keystrokes("k");
    assert_eq!(current(&hub, cx).as_deref(), Some("src/f0.rs"));
    click(cx, "pr-guide-next-stop");
    assert_eq!(current(&hub, cx).as_deref(), Some("src/f5.rs"));

    // "Lista": the forge's order, no stop over the patch.
    click(cx, "pr-guide-show-list");
    assert!(cx.debug_bounds("pr-guide-stop-0").is_none());
    assert!(cx.debug_bounds("pr-guide-stop").is_none());
    assert!(cx.debug_bounds("pr-file-8").is_some());
    cx.simulate_keystrokes("j");
    assert_eq!(current(&hub, cx).as_deref(), Some("src/f5.rs"));
    click(cx, "pr-guide-show-guide");
    assert!(cx.debug_bounds("pr-guide-stop-0").is_some());

    // The guide and the verdict stay with the pull request.
    hub.update(cx, |hub, cx| {
        let kept = hub.kept(cx);
        let read = kept.clone();
        let back: crate::data::pr_review_drafts::Kept =
            serde_json::from_slice(&serde_json::to_vec(&read).unwrap()).unwrap();
        assert_eq!(back, kept);
        hub.review.guide = None;
        hub.review.verdict = None;
        hub.apply_kept(back, cx);
    });
    cx.run_until_parked();
    assert!(hub.read_with(cx, |hub, _| hub.review.guide.is_some()
        && hub.review.verdict.is_some()));

    // The summary carries the verdict and the guide; "Ler no Código" opens
    // the first stop.
    hub.update(cx, |hub, cx| hub.set_tab(Tab::Summary, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("pr-summary-verdict").is_some());
    assert!(cx.debug_bounds("pr-summary-guide").is_some());
    click(cx, "pr-summary-read-guide");
    assert_eq!(hub.read_with(cx, |hub, _| hub.tab), Tab::Code);
    assert_eq!(current(&hub, cx).as_deref(), Some("src/f1.rs"));
    assert!(cx.debug_bounds("pr-guide-stop").is_some());
}
