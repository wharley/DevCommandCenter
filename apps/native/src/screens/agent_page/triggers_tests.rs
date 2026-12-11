//! "Gatilhos" on the Reviewer's page, driven headlessly: off until the
//! person turns it on, with the ceilings and today's runs in sight; no other
//! agent has the card.

use gpui::{AppContext, BorrowAppContext, Modifiers, TestAppContext, WindowAppearance};

use super::AgentPage;
use crate::data::agent_auto_send::ReviewSend;
use crate::data::agent_triggers::{AgentTriggers, Trigger};
use crate::data::agents::AgentRecord;
use crate::data::loader::SidebarData;
use crate::screens::composer::Composer;
use crate::screens::sidebar::Sidebar;
use crate::theme::{Theme, ThemePreference};

fn agent(id: &str, preset: &str) -> AgentRecord {
    AgentRecord {
        projects: Vec::new(),
        monthly_token_limit: None,
        tool_access: Default::default(),
        auto_start_tasks: false,
        may_call: Vec::new(),
        account_id: None,
        paths: Vec::new(),
        skills: Vec::new(),
        id: id.into(),
        name: "Revisor".into(),
        preset: Some(preset.into()),
        avatar: dcc_core::domain::agent::AgentAvatar {
            shape: "octopus".to_string(),
            accessory: "none".to_string(),
            color: "violet".into(),
            arms: 3,
            eyes: "round".into(),
        },
        provider_id: None,
        model: None,
        effort: None,
        kickoff_prompt: String::new(),
        role: String::new(),
        offer_prompt: String::new(),
        extra_instructions: String::new(),
        sessions: Vec::new(),
    }
}

#[gpui::test]
fn the_reviewers_trigger_is_off_until_turned_on(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("agent-triggers.json");
    let seen = dir.path().join("seen.json");
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_input::bind_keys(cx);
        cx.set_global(AgentTriggers::load(file.clone()));
    });
    let (page, cx) = cx.add_window_view(move |window, cx| {
        let sidebar = cx.new(|cx| Sidebar::new(false, false, false, seen, cx));
        let composer = cx.new(|cx| Composer::new(window, cx));
        AgentPage::new("a-1".into(), sidebar, composer, cx)
    });
    // Tall enough for "Editar": the form, then the triggers.
    cx.simulate_resize(gpui::size(gpui::px(1100.0), gpui::px(5000.0)));
    page.update(cx, |page, cx| {
        page.sidebar.update(cx, |sidebar, cx| {
            sidebar.apply_for_tests(
                SidebarData {
                    agents: vec![agent("a-1", "reviewer"), agent("a-2", "")],
                    ..SidebarData::default()
                },
                cx,
            )
        })
    });
    cx.run_until_parked();
    super::tests::open_edit(&page, super::agent_sheet::SheetView::Triggers, cx);
    assert!(cx.debug_bounds("agent-triggers").is_some());
    assert!(cx.debug_bounds("agent-triggers-limits").is_some());
    // "Teto por dia": 5 by default, with 10, 20 and no ceiling to pick.
    assert!(cx.debug_bounds("agent-triggers-ceiling").is_some());
    // The switch sits inside the card, however long its text.
    let card = cx.debug_bounds("agent-triggers").unwrap();
    let switch = cx.debug_bounds("agent-trigger-prUpdated").unwrap();
    assert!(
        switch.right() <= card.right() && switch.left() >= card.left(),
        "{switch:?} outside {card:?}"
    );
    let on = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            cx.global::<AgentTriggers>()
                .is_on("a-1", Trigger::PrUpdated)
        })
    };
    assert!(!on(cx));
    let mood = |cx: &mut gpui::VisualTestContext| {
        page.update(cx, |page, cx| page.sidebar.read(cx).mood("a-1", cx))
    };
    assert_eq!(
        mood(cx),
        Some(crate::agent::Mood::Asleep),
        "nothing wakes it"
    );

    let switch = cx.debug_bounds("agent-trigger-prUpdated").unwrap();
    cx.simulate_click(switch.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(on(cx));
    // The CI trigger has its own switch, still off.
    assert!(cx.debug_bounds("agent-trigger-ciFailed").is_some());
    assert!(cx.debug_bounds("agent-trigger-reviewReceived").is_some());
    assert!(cx.update(|_, cx| !cx.global::<AgentTriggers>().is_on("a-1", Trigger::CiFailed)));
    assert!(AgentTriggers::load(file).is_on("a-1", Trigger::PrUpdated));
    assert_eq!(
        mood(cx),
        Some(crate::agent::Mood::Watching),
        "a trigger is on"
    );

    // "Enviar sem perguntar": asking until the person picks more, and then
    // it holds only in the projects picked.
    let send = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| cx.global::<AgentTriggers>().review_send_choice("a-1"))
    };
    // It has its own row in the sheet.
    page.update(cx, |page, cx| {
        page.set_sheet_view(super::agent_sheet::SheetView::AutoSend, cx)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("agent-auto-send").is_some());
    assert_eq!(send(cx), ReviewSend::Ask);
    assert!(cx.debug_bounds("agent-auto-send-review-places").is_none());
    // Its three choices are there (the card sits below the fold here, so
    // the choice is made in the store the buttons write to).
    assert!(cx.debug_bounds("agent-auto-send-review-2").is_some());
    cx.update(|_, cx| {
        cx.update_global::<AgentTriggers, _>(|triggers, _| {
            triggers.set_review_send("a-1", ReviewSend::Decide)
        })
    });
    page.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(send(cx), ReviewSend::Decide);
    assert!(cx.debug_bounds("agent-auto-send-review-nowhere").is_some());
    cx.update(|_, cx| {
        let triggers = cx.global::<AgentTriggers>();
        assert_eq!(triggers.review_send("a-1", "app"), ReviewSend::Ask);
    });

    // Any agent has triggers; the hub's reviews stay the Reviewer's.
    page.update(cx, |page, cx| page.show("a-2".into(), cx));
    cx.run_until_parked();
    super::tests::open_edit(&page, super::agent_sheet::SheetView::AutoSend, cx);
    // Another agent has no review to send, only the delivery of the tasks
    // it opens: asking, and no reply grant (a reply always waits).
    assert!(cx.debug_bounds("agent-auto-send").is_some());
    assert!(cx.debug_bounds("agent-auto-send-review-0").is_none());
    assert!(cx.debug_bounds("agent-auto-send-reply-1").is_none());
    assert!(cx.debug_bounds("agent-auto-send-deliver-1").is_some());
    assert!(cx.debug_bounds("agent-auto-send-deliver-places").is_none());
    cx.update(|_, cx| {
        cx.update_global::<AgentTriggers, _>(|triggers, _| triggers.set_deliver("a-2", true))
    });
    page.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(cx.debug_bounds("agent-auto-send-deliver-places").is_some());
    // "Conferir" says it: delivering with no project holds nowhere.
    assert!(cx.debug_bounds("agent-auto-send-gaps").is_some());
    assert!(cx.debug_bounds("agent-auto-send-deliver-nowhere").is_some());
    page.update(cx, |page, cx| {
        page.set_sheet_view(super::agent_sheet::SheetView::Triggers, cx)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("agent-triggers").is_some());
    assert!(cx.debug_bounds("agent-trigger-prUpdated").is_none());
    assert!(cx.debug_bounds("agent-trigger-ciFailed").is_some());
    assert!(cx.debug_bounds("agent-trigger-taskStalled").is_some());
}
