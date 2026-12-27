use super::super::machine_lists::tests::{conversation, task};
use super::deliver::finished;
use super::marks::{Marks, Phase, RuleMark};
use super::rules::{ended_turn, owed, Owed};
use crate::task_list::{TaskAgentSession, TaskList};
use dcc_core::domain::session::{TurnId, WorkspaceSessionSummary};
use dcc_tauri::commands::pr_hub_since::{PullRequestHubReviewed, PullRequestHubSinceReview};

fn reviewed(number: u32, commits: u32, last: Option<&str>) -> PullRequestHubReviewed {
    PullRequestHubReviewed {
        url: format!("https://github.com/acme/app/pull/{number}"),
        number,
        repository: "acme/app".into(),
        title: String::new(),
        author: None,
        state: "COMMENTED".into(),
        since: PullRequestHubSinceReview {
            reviewed_at: "2026-12-27T10:00:00Z".into(),
            commits,
            replies: 0,
            last_activity: last.map(str::to_string),
        },
    }
}

#[test]
fn a_reviewed_pull_request_that_moved_is_told_once_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let mut marks = Marks::load(dir.path());
    let old = reviewed(1, 1, Some("2026-12-27T11:00:00Z"));
    assert!(
        marks.news(&[old.clone()]).is_empty(),
        "the first search is old news"
    );
    let moved = reviewed(1, 2, Some("2026-12-27T12:00:00Z"));
    let quiet = reviewed(2, 0, None);
    let news = marks.news(&[moved.clone(), quiet.clone()]);
    assert_eq!(news.iter().map(|pr| pr.number).collect::<Vec<_>>(), [1]);
    let mut again = Marks::load(dir.path());
    assert!(again.news(&[moved, quiet]).is_empty(), "never twice");
}

#[test]
fn the_rules_are_checked_once_a_turn_and_sent_back_once() {
    let mark = |phase| RuleMark {
        turn: "s-1:10".into(),
        phase,
    };
    assert_eq!(owed(None, "s-1:10"), Owed::Check { sent_back: false });
    assert_eq!(owed(Some(&mark(Phase::SentBack)), "s-1:10"), Owed::Nothing);
    assert_eq!(
        owed(Some(&mark(Phase::SentBack)), "s-1:20"),
        Owed::Check { sent_back: true }
    );
    // The person went on after being told: a new turn is theirs again.
    assert_eq!(
        owed(Some(&mark(Phase::Told)), "s-1:20"),
        Owed::Check { sent_back: false }
    );
}

#[test]
fn a_delivery_is_tried_once_and_old_turns_are_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let mut marks = Marks::load(dir.path());
    marks.try_once("w-1:f:1:0");
    let marks = Marks::load(dir.path());
    assert!(marks.was_tried("w-1:f:1:0"));
    assert!(!marks.was_tried("w-1:g:1:0"));
    assert!(marks.is_old("2020-01-01T00:00:00Z"));
    assert!(!marks.is_old("2099-01-01T00:00:00Z"));
    assert!(marks.is_old("no time"));
}

#[test]
fn the_task_of_an_open_pull_request_is_known_once_it_merges() {
    let dir = tempfile::tempdir().unwrap();
    let mut marks = Marks::load(dir.path());
    let open = [("u/1".to_string(), "w-1".to_string())].into();
    marks.follow(open, |_| true);
    marks.follow(Default::default(), |url| url == "u/1");
    assert_eq!(marks.task_of("u/1"), Some("w-1"), "merged, still listed");
    marks.follow(Default::default(), |_| false);
    assert_eq!(marks.task_of("u/1"), None);
}

/// A conversation whose last turn is as `state` says.
fn turn(id: &str, state: &str, started: &str, ended: Option<&str>) -> WorkspaceSessionSummary {
    WorkspaceSessionSummary {
        last_turn_state: Some(state.into()),
        last_turn_started_at: Some(started.into()),
        last_turn_completed_at: ended.map(str::to_string),
        ..conversation(id, "t-1")
    }
}

const T1: &str = "2026-12-27T10:00:00Z";
const T2: &str = "2026-12-27T11:00:00Z";
const T3: &str = "2026-12-27T12:00:00Z";

#[test]
fn only_a_turn_that_ended_by_itself_is_a_tasks_work() {
    let done = turn("s-1", "completed", T1, Some(T2));
    let ended = ended_turn(&[done.clone()], &Default::default()).unwrap();
    assert_eq!(ended.key(), format!("s-1:{T2}"));
    // Stopped by the person, after it or in another conversation of it.
    let stopped = turn("s-2", "aborted", T2, Some(T3));
    assert_eq!(
        ended_turn(&[done.clone(), stopped], &Default::default()),
        None
    );
    let running = turn("s-2", "running", T2, None);
    assert_eq!(
        ended_turn(&[done.clone(), running], &Default::default()),
        None
    );
    // The Reviewer read it after: the task's turn is still the last one.
    let review = turn("s-rev", "completed", T2, Some(T3));
    let reviewer = ["s-rev"].into();
    let ended = ended_turn(&[done, review], &reviewer).unwrap();
    assert_eq!(ended.session_id, "s-1");
}

/// The agent "dev" opened "t-1" from "s-home"; its work is in "s-1".
fn opened_list() -> TaskList {
    let mut list = TaskList::default();
    let mut own = task("t-1");
    own.worktree_path = Some("/home/dcc/tree".into());
    list.workspaces.push(own);
    list.sessions
        .insert("t-1".into(), vec![turn("s-1", "completed", T1, Some(T2))]);
    list.agent_sessions = serde_json::from_value::<Vec<TaskAgentSession>>(serde_json::json!([{
        "sessionId": "s-home", "agentId": "dev", "workspaceId": "w-home",
        "projectId": "p", "title": null, "updatedAt": T1,
    }]))
    .unwrap();
    list.delegations = serde_json::from_value(serde_json::json!([{
        "id": "d-1", "parentSessionId": "s-home", "parentTurnId": "turn",
        "childSessionId": "s-1", "workspaceId": "w-home",
        "targetProviderId": "claude_code", "mode": "implement", "status": "running",
        "prompt": "", "contextPolicy": { "type": "minimal" },
        "budget": { "turnLimit": null, "timeoutSeconds": null, "allowFileEdits": true,
                    "newTask": { "projectId": "p", "project": "Checkout", "rootPath": "/w",
                                 "baseBranch": "main", "worktree": true, "workspaceId": "t-1" } },
        "resultSummary": null, "touchedFiles": [], "diffSummary": null,
        "validationSummary": null, "createdAt": T1, "updatedAt": T1,
        "kind": "task", "reportedTurnId": "turn-1"
    }]))
    .unwrap();
    list
}

#[test]
fn a_task_an_agent_finished_is_ready_and_no_other_is() {
    let list = opened_list();
    let ready = finished(&list);
    assert_eq!(ready.len(), 1);
    assert_eq!(
        (ready[0].agent_id.as_str(), ready[0].root.as_str()),
        ("dev", "/home/dcc/tree")
    );

    // Still at work, by what it reported.
    let mut other = opened_list();
    other.delegations[0].reported_turn_id = None::<TurnId>;
    assert!(finished(&other).is_empty());
    // In the project's own checkout.
    let mut other = opened_list();
    other.workspaces[0].worktree_path = None;
    assert!(finished(&other).is_empty());
    // The person went on in a conversation of their own.
    let mut other = opened_list();
    let theirs = turn("s-9", "completed", T2, Some(T3));
    other.sessions.get_mut("t-1").unwrap().push(theirs);
    assert!(finished(&other).is_empty());
    // A task the person opened.
    let mut other = opened_list();
    other.delegations.clear();
    assert!(finished(&other).is_empty());
}
