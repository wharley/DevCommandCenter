//! "Detalhes da tarefa" driven headlessly: it shows only with room (and
//! keeps showing once its own share counts), takes the editor and the
//! delivery out of the header and the port out of the footer, and its rows
//! reach the same places theirs did.

use std::rc::Rc;

use gpui::{TestAppContext, px, size};

use super::{CARD_SPACE, MIN_LANE, fits};
use crate::data::conversation::{Conversation, ExecutionContext};
use crate::screens::conversation::header_tests::{click, data, open};

#[test]
fn the_card_needs_room_beside_the_conversation() {
    assert!(!fits(0.0), "not laid out yet");
    assert!(!fits(MIN_LANE + CARD_SPACE - 1.0));
    assert!(fits(MIN_LANE + CARD_SPACE));
}

fn with_context(sequence: u64) -> Conversation {
    let mut next = data();
    next.context = Some(ExecutionContext {
        project_label: Some("Checkout".into()),
        isolated: true,
        port: Some(41140),
        ..ExecutionContext::default()
    });
    next.workspace_path = Some("/tmp/checkout".into());
    next.last_sequence = sequence;
    next
}

#[gpui::test]
fn a_wide_window_gathers_the_task_in_one_card(cx: &mut TestAppContext) {
    use dcc_core::domain::execution_dock::{
        DockActionContext, DockChangeSummary, DockGitState, resolve_dock_actions,
        resolve_dock_status,
    };

    use crate::data::delivery_rail::{Standing, Step, StepState};
    use crate::screens::code_column::delivery::{DeliveryDetails, DockControls};
    use crate::screens::conversation::header::delivery::DeliveryButtonsEvent;

    let (view, cx, events, _server) = open(cx, vec![("/never", 200, "{}".into())]);
    cx.simulate_resize(size(px(1400.0), px(900.0)));
    view.update(cx, |view, cx| view.apply(Rc::new(with_context(9)), cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("details-card").is_some(), "room for it");
    assert!(
        cx.debug_bounds("header-editor").is_none(),
        "the editor moved into the card"
    );
    assert!(cx.debug_bounds("task-port").is_none(), "and the port");
    assert!(
        cx.debug_bounds("details-delivery").is_none(),
        "no checkout yet"
    );

    let card = cx.update(|_, cx| view.read(cx).delivery_card.clone());
    let sink = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&card, move |_, event: &DeliveryButtonsEvent, _| {
            sink.borrow_mut().push(match event {
                DeliveryButtonsEvent::ReviewChanges => "review-changes",
                DeliveryButtonsEvent::Run(_) => "run-delivery",
                DeliveryButtonsEvent::DeliverProjects => "deliver-projects",
                DeliveryButtonsEvent::AskReviewer(_) => "ask-reviewer",
            })
        })
        .detach();
    });
    let summary = DockChangeSummary {
        files: 2,
        additions: 8,
        deletions: 3,
        has_remote: Some(true),
        ..DockChangeSummary::default()
    };
    let context = DockActionContext::from_summary(
        Some(dcc_core::domain::commit_mode::CommitMode::CommitAndPush),
        false,
        false,
        Some(&summary),
    );
    card.update(cx, |card, cx| {
        let controls = DockControls {
            status: resolve_dock_status(Some(&summary), DockGitState::Ready),
            actions: resolve_dock_actions(&context),
            busy: false,
            loading: false,
            request_label: "PR",
            project: None,
            batch: None,
            reviewer: None,
        };
        let steps = Step::ALL
            .iter()
            .enumerate()
            .map(|(index, step)| {
                let state = if index == 0 {
                    StepState::Current
                } else {
                    StepState::Todo
                };
                (*step, state, step.key().into())
            })
            .collect();
        let details = DeliveryDetails {
            steps,
            standing: Standing::ToCommit,
            standing_text: "2 arquivos para commitar".into(),
            approvals: None,
            branch: Some("dcc/checkout".into()),
            request_url: None,
        };
        card.set(Some(controls), Some(details), cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("details-delivery").is_some());
    assert!(cx.debug_bounds("details-rail").is_some());
    assert!(cx.debug_bounds("details-branch").is_some());
    click(cx, "details-changes");
    click(cx, "details-next-step");
    click(cx, "details-port");
    click(cx, "details-editor");
    {
        let events = events.borrow();
        assert_eq!(
            &events[..3],
            ["review-changes", "run-delivery", "browser-at"]
        );
        assert_eq!(events.len(), 4, "the editor opened: {events:?}");
    }

    // Narrow: the card goes, the header and the footer have it all again.
    cx.simulate_resize(size(px(900.0), px(900.0)));
    cx.run_until_parked();
    // The frame the probe asks for once it measured the narrower area.
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert!(cx.debug_bounds("details-card").is_none());
    assert!(cx.debug_bounds("header-editor").is_some());
    assert!(cx.debug_bounds("task-port").is_some());
    view.read_with(cx, |view, cx| {
        assert!(!view.composer.read(cx).details_beside);
    });
}

#[gpui::test]
fn what_the_machine_keeps_on_sits_under_the_port(cx: &mut TestAppContext) {
    use dcc_infra::always_on::{Health, Shown};
    let (view, cx, _, _server) = open(cx, vec![("/never", 200, "{}".into())]);
    cx.simulate_resize(size(px(1400.0), px(900.0)));
    let mut next = with_context(9);
    if let Some(context) = &mut next.context {
        context.always_on = [
            ("Banco de produção", Health::Up),
            (
                "Um nome bem comprido para o banco de homologação da loja",
                Health::NeedsPerson,
            ),
        ]
        .map(|(name, health)| Shown {
            name: name.into(),
            port: 5544,
            health,
        })
        .to_vec();
    }
    view.update(cx, |view, cx| view.apply(Rc::new(next), cx));
    cx.run_until_parked();
    let project = cx.debug_bounds("details-project").unwrap();
    let first = cx.debug_bounds("details-always-on-0").unwrap();
    let long = cx.debug_bounds("details-always-on-1").unwrap();
    assert!(first.top() >= project.bottom() && long.top() >= first.bottom());
    // A long name is cut, never pushing the card or a second line.
    assert_eq!(long.size, first.size);
}
