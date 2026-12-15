//! The pull request cards in the conversation, driven headlessly against a
//! fake desktop: a task an agent opened ends a turn with work, "Abrir PR?"
//! asks once with "Agora não" first; "Agora" sends through the delivery
//! route and the card turns into its answer; with the pull request open,
//! "Fazer merge?" reads it and merges only the commit it showed. A task
//! the person stopped asks nothing.

use dcc_core::domain::attention::{AgentActivity, AgentActivityState};
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::AgentPage;
use super::change_card_tests::{click, open_pr, room_with_task, snapshot, task};
use super::room::TeamRoom;
use crate::data::activity::TaskActivity;
use crate::data::loader::SidebarData;
use crate::data::pr_ask_store::{Answer, PrAsks};
use crate::data::task_agents::OpenedTask;
use crate::data::tasks::TaskStatus;
use crate::data::team_room::{HomeFeed, RoomLine, Speaker};

fn ended(state: AgentActivityState) -> TaskActivity {
    let at = (chrono::Utc::now() - chrono::Duration::minutes(2)).to_rfc3339();
    TaskActivity {
        activity: AgentActivity {
            state,
            started_at: None,
            completed_at: Some(at.clone()),
            waiting_since: None,
            usage_limit: None,
        },
        last_interaction_at: None,
        waiting_session_ids: Vec::new(),
        running_session_ids: Vec::new(),
        completed_by_session: vec![("child".into(), at)],
    }
}

fn data(state: AgentActivityState) -> SidebarData {
    SidebarData {
        tasks: vec![task(TaskStatus::Ready)],
        activities: [("w-campo".to_string(), ended(state))].into(),
        opened_tasks: [(
            "w-campo".to_string(),
            OpenedTask {
                agent_id: "dev".into(),
                session_id: "s-home".into(),
                task_session_id: Some("child".into()),
                continued: false,
            },
        )]
        .into(),
        ..SidebarData::default()
    }
}

fn room(page: &Entity<AgentPage>, cx: &mut VisualTestContext) -> Entity<TeamRoom> {
    page.read_with(cx, |page, _| page.room.as_ref().unwrap().0.clone())
}

fn answer(cx: &mut VisualTestContext, number: Option<u32>) -> Option<Answer> {
    cx.update(|_, cx| {
        cx.global::<PrAsks>()
            .answer("w-campo", number)
            .map(|answered| answered.answer)
    })
}

#[gpui::test]
fn a_finished_task_asks_to_open_its_pull_request_then_to_merge_it(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(PrAsks::load(None)));
    let (page, cx, _) = room_with_task(
        cx,
        data(AgentActivityState::Completed),
        Some(snapshot(None)),
    );
    assert!(cx.debug_bounds("pr-ask-ship-w-campo").is_some());
    assert!(cx.debug_bounds("pr-ask-merge-w-campo").is_none());
    let not_now = cx.debug_bounds("pr-ask-ship-not-now-w-campo").unwrap();
    let now = cx.debug_bounds("pr-ask-ship-now-w-campo").unwrap();
    assert!(not_now.origin.x < now.origin.x, "\"Agora não\" comes first");

    // "Agora não", then "Perguntar de novo": the card asks again.
    click(cx, "pr-ask-ship-not-now-w-campo");
    assert_eq!(answer(cx, None), Some(Answer::NotNow));
    assert!(cx.debug_bounds("pr-ask-ship-now-w-campo").is_none());
    click(cx, "pr-ask-again-w-campo");
    assert!(cx.debug_bounds("pr-ask-ship-now-w-campo").is_some());

    // "Agora": the delivery route, with the changes it read.
    let (port, desktop) = crate::test_support::fake_desktop_answers(vec![
        (200, r#"{"changesToken":"tok-1"}"#.into()),
        (200, r#"{"ok":true}"#.into()),
    ]);
    let room = room(&page, cx);
    room.update(cx, |room, _| {
        room.api = Some(crate::data::desktop_api::DesktopApi::new(port, "k"));
    });
    click(cx, "pr-ask-ship-now-w-campo");
    assert!(crate::test_support::desktop_done(&desktop, || cx.run_until_parked()));
    let calls = desktop.join().unwrap();
    assert!(calls[0].0.contains("/api/v1/workspaces/w-campo/delivery"));
    assert!(calls[1].0.contains("/delivery/request"), "{:?}", calls[1].0);
    let body: serde_json::Value = serde_json::from_str(&calls[1].1).unwrap();
    assert_eq!(body["changesToken"], "tok-1");
    assert_eq!(body["draft"], false);
    cx.run_until_parked();
    assert_eq!(answer(cx, None), Some(Answer::Opened));
    // The answer keeps the branch git read, for when the task is completed.
    let kept = cx.update(|_, cx| cx.global::<PrAsks>().branch("w-campo"));
    assert_eq!(kept.as_deref(), Some("dcc/campo"));

    // Its pull request open and ready: the merge question reads it, then
    // merges the commit it showed.
    let detail = serde_json::json!({
        "checks": [{"name": "test", "state": "success"}],
        "mergeCapabilities": {
            "allowedMethods": ["squash"], "viewerCanMerge": true,
            "mergeable": "MERGEABLE", "headSha": "a41f9c2e", "mergeStateStatus": "CLEAN"
        }
    });
    let (port, desktop) = crate::test_support::fake_desktop_answers(vec![
        (200, detail.to_string()),
        (200, r#"{"status":"merged","branchDeleted":false}"#.into()),
    ]);
    page.update(cx, |page, cx| {
        page.sidebar.update(cx, |sidebar, cx| {
            sidebar.set_git_for_tests("w-campo", snapshot(Some(open_pr())), cx)
        });
    });
    // The sidebar's read brought the feeds again: the answer is put back.
    room.update(cx, |room, cx| {
        room.api = Some(crate::data::desktop_api::DesktopApi::new(port, "k"));
        let mut feed = HomeFeed::new("dev", "s-home");
        feed.lines = vec![RoomLine {
            key: "s-home:t".into(),
            agent_id: "dev".into(),
            session_id: "s-home".into(),
            speaker: Speaker::Agent,
            text: "Implementei o envio do campo.".into(),
            at: "2026-11-09T10:06:00Z".into(),
            receipt: None,
            tasks: vec!["t-1".into()],
            steps: Default::default(),
        }];
        room.take(vec![feed]);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("pr-ask-ship-w-campo").is_some(),
        "its answer stays"
    );
    for _ in 0..50 {
        cx.run_until_parked();
        let ready = room.read_with(cx, |room, _| {
            matches!(
                room.pr_ask.looks.get("w-campo:1032"),
                Some(super::room_pr_ask::Look::Ready(_))
            )
        });
        if ready {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    click(cx, "pr-ask-merge-now-w-campo");
    assert!(crate::test_support::desktop_done(&desktop, || cx.run_until_parked()));
    let calls = desktop.join().unwrap();
    assert!(calls[1].0.contains("/api/v1/pull-request-hub/merge"));
    let body: serde_json::Value = serde_json::from_str(&calls[1].1).unwrap();
    assert_eq!(body["expectedHeadSha"], "a41f9c2e");
    assert_eq!(body["method"], "squash");
    assert_eq!(body["number"], 1032);
    assert_eq!(body["repositoryRoot"], "/w/campo");
    cx.run_until_parked();
    assert_eq!(answer(cx, Some(1032)), Some(Answer::Merged));
    assert!(cx.debug_bounds("pr-ask-merge-now-w-campo").is_none());
}

#[gpui::test]
fn a_task_the_person_stopped_asks_nothing(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(PrAsks::load(None)));
    let (_, cx, _) = room_with_task(cx, data(AgentActivityState::Aborted), Some(snapshot(None)));
    assert!(cx.debug_bounds("room-report-delivery-0-0").is_some());
    assert!(cx.debug_bounds("pr-ask-ship-w-campo").is_none());
}

#[gpui::test]
fn a_completed_task_keeps_the_branch_its_answer_named(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let mut asks = PrAsks::load(None);
        asks.put("w-campo", None, Answer::Opened, Some("dcc/campo".into()));
        cx.set_global(asks);
    });
    // Its worktree is gone: git is no longer read, the answer says it.
    let (_, cx, _) = room_with_task(cx, data(AgentActivityState::Completed), None);
    assert!(cx.debug_bounds("pr-ask-ship-w-campo").is_some());
    let branch = cx.update(|_, cx| cx.global::<PrAsks>().branch("w-campo"));
    assert_eq!(branch.as_deref(), Some("dcc/campo"));
}
