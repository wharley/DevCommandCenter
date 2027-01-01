//! The launch's steps with fakes: the happy path, a failure keeping what
//! is known, a launch another run already holds, and the journal's shape.

use std::cell::RefCell;

use super::*;

#[derive(Default)]
struct Fake {
    calls: RefCell<Vec<String>>,
    fail_at: Option<&'static str>,
    begun: Option<Launch>,
}

impl Fake {
    fn step(&self, name: &str) -> Result<(), String> {
        self.calls.borrow_mut().push(name.to_string());
        if self.fail_at == Some(name) {
            Err(format!("{name} failed"))
        } else {
            Ok(())
        }
    }
}

impl Steps for Fake {
    fn begin(&self, launch: &Launch) -> Result<Launch, String> {
        self.step("begin")?;
        Ok(self.begun.clone().unwrap_or_else(|| launch.clone()))
    }
    fn checkpoint(&self, launch: &Launch) -> Result<Launch, String> {
        self.step(&format!("checkpoint {}", launch.phase))?;
        Ok(launch.clone())
    }
    fn create_task(&self, _: &Launch) -> Result<String, String> {
        self.step("create")?;
        Ok("w-1".into())
    }
    fn start_session(&self, launch: &Launch) -> Result<String, String> {
        assert_eq!(launch.workspace_id.as_deref(), Some("w-1"));
        self.step("start")?;
        Ok("s-1".into())
    }
    fn send(&self, launch: &Launch) -> Result<(), String> {
        assert_eq!(launch.session_id.as_deref(), Some("s-1"));
        self.step("send")
    }
}

fn request() -> Request {
    Request {
        without_project: false,
        machine: None,
        clone_url: None,
        name: "app".into(),
        include_linked_folders: true,
        project_id: "p-1".into(),
        root_path: "/repo".into(),
        base_branch: "main".into(),
        isolation_mode: WORKTREE.into(),
        provider_id: "codex".into(),
        model_id: "gpt".into(),
        provider_runtime: None,
        turn: Turn {
            raw_prompt: "  Corrija o login\ncom testes".into(),
            envelope: Envelope {
                effort: Some("high".into()),
                plan_mode: true,
                ..Envelope::default()
            },
        },
    }
}

#[test]
fn a_launch_saves_each_step_before_the_next() {
    let fake = Fake::default();
    let mut seen = Vec::new();
    let done = execute(Launch::new(request()), &fake, &mut |launch| {
        seen.push((launch.phase.clone(), launch.revision))
    });
    assert_eq!(done.phase, "completed");
    assert_eq!(
        fake.calls.borrow().as_slice(),
        [
            "begin",
            "checkpoint creating",
            "create",
            "checkpoint workspaceReady",
            "checkpoint starting",
            "start",
            "checkpoint sessionReady",
            "checkpoint sending",
            "send",
            "checkpoint completed",
        ]
    );
    assert_eq!(seen.last(), Some(&("completed".to_string(), 6)));
    assert_eq!(
        (done.workspace_id.as_deref(), done.session_id.as_deref()),
        (Some("w-1"), Some("s-1"))
    );
}

#[test]
fn a_failure_keeps_what_is_known_and_never_sends_twice() {
    let fake = Fake {
        fail_at: Some("start"),
        ..Fake::default()
    };
    let done = execute(Launch::new(request()), &fake, &mut |_| {});
    assert_eq!(done.phase, "failed");
    assert_eq!(done.error.as_deref(), Some("start failed"));
    assert_eq!(
        done.workspace_id.as_deref(),
        Some("w-1"),
        "the task stays known"
    );
    assert!(!fake.calls.borrow().iter().any(|call| call == "send"));
    assert_eq!(
        fake.calls.borrow().last().map(String::as_str),
        Some("checkpoint failed")
    );
    // The failure's own checkpoint lost: failed anyway, nothing retried.
    let lost = Fake {
        fail_at: Some("checkpoint sending"),
        ..Fake::default()
    };
    let done = execute(Launch::new(request()), &lost, &mut |_| {});
    assert_eq!(done.phase, "failed");
    assert!(!lost.calls.borrow().iter().any(|call| call == "send"));
}

#[test]
fn a_launch_already_begun_elsewhere_is_left_alone() {
    let mut other = Launch::new(request());
    other.phase = "sending".into();
    let fake = Fake {
        begun: Some(other.clone()),
        ..Fake::default()
    };
    let done = execute(Launch::new(request()), &fake, &mut |_| {});
    assert_eq!(done, other);
    assert_eq!(fake.calls.borrow().as_slice(), ["begin"]);
}

#[test]
fn the_request_reads_like_the_desktops() {
    let request = request();
    assert_eq!(request.task_name(), "Corrija o login");
    let options = request.turn_options();
    assert_eq!(
        (
            options.provider_id.as_deref(),
            options.effort.as_deref(),
            options.plan_mode
        ),
        (Some("codex"), Some("high"), true)
    );
    let json = serde_json::to_value(Launch::new(request)).unwrap();
    assert_eq!(
        json["request"]["turn"]["rawPrompt"],
        "  Corrija o login\ncom testes"
    );
    assert_eq!(json["request"]["isolationMode"], "protectedWorktree");
    assert_eq!(json["phase"], "pending");
    assert_eq!(json["workspaceId"], Value::Null);
}

/// The steps' calls, as the fake desktop heard them.
fn calls(request: Request, answers: Vec<serde_json::Value>) -> Vec<(String, String)> {
    let answers = answers.iter().map(|body| (200, body.to_string())).collect();
    let (port, server) = crate::test_support::fake_desktop_answers(answers);
    let steps = DesktopSteps {
        api: DesktopApi::new(port, "k"),
        db_path: "/nonexistent".into(),
    };
    let mut launch = Launch::new(request);
    launch.workspace_id = Some(steps.create_task(&launch).unwrap());
    launch.session_id = Some(steps.start_session(&launch).unwrap());
    steps.send(&launch).unwrap();
    server.join().unwrap()
}

#[test]
fn a_task_of_a_machine_is_created_started_and_sent_there() {
    let request = Request {
        machine: Some("m-1".into()),
        include_linked_folders: false,
        ..request()
    };
    let seen = calls(
        request,
        vec![
            json!({ "workspaceId": "w-9", "setupReport": { "status": "skipped", "steps": [], "message": null }, "setupHints": [] }),
            json!({ "session": { "id": "s-9" } }),
            json!({ "turn": { "id": "t-9" } }),
        ],
    );
    let lines: Vec<&str> = seen.iter().map(|(line, _)| line.as_str()).collect();
    assert_eq!(
        lines,
        [
            "POST /api/v1/machines/m-1/tasks",
            "POST /api/v1/machines/m-1/proxy/api/v1/sessions/start",
            "POST /api/v1/machines/m-1/proxy/api/v1/sessions/s-9/turns",
        ]
    );
    let created: Value = serde_json::from_str(&seen[0].1).unwrap();
    assert_eq!(created["workspaceRoot"], "/repo");
    assert_eq!(created["includeLinkedFolders"], false);
    let started: Value = serde_json::from_str(&seen[1].1).unwrap();
    assert_eq!(
        (&started["workspaceId"], &started["projectId"]),
        (&json!("w-9"), &json!("p-1"))
    );
}

#[test]
fn a_project_the_machine_lacks_is_cloned_and_its_task_named() {
    let request = Request {
        machine: Some("m-1".into()),
        clone_url: Some("git@github.com:a/app.git".into()),
        ..request()
    };
    let seen = calls(
        request,
        vec![
            json!({ "workspaceId": "w-9", "setupReport": { "status": "skipped", "steps": [], "message": null }, "setupHints": [] }),
            json!({ "session": { "id": "s-9" } }),
            json!({}),
            json!({ "turn": { "id": "t-9" } }),
        ],
    );
    assert_eq!(seen[0].0, "POST /api/v1/machines/m-1/tasks/clone");
    let cloned: Value = serde_json::from_str(&seen[0].1).unwrap();
    assert_eq!(cloned["repositoryUrl"], "git@github.com:a/app.git");
    assert!(seen[2].0.ends_with("/sessions/s-9/task-title"));
    let named: Value = serde_json::from_str(&seen[2].1).unwrap();
    assert_eq!(named["title"], "Corrija o login");
}

/// A launch of "Sem projeto" on `machine`, its task created: the requests.
fn conversation_steps(
    machine: Option<&str>,
    routes: Vec<(&'static str, u16, String)>,
) -> Vec<(String, String)> {
    let (port, desktop) = crate::test_support::fake_desktop_routes(routes);
    let steps = DesktopSteps {
        api: DesktopApi::new(port, "k"),
        db_path: "/nonexistent/database.sqlite".into(),
    };
    let mut launch = Launch::new(Request {
        without_project: true,
        machine: machine.map(str::to_string),
        project_id: String::new(),
        ..request()
    });
    let task = steps.create_task(&launch).unwrap();
    assert_eq!(task, "w-1");
    launch.workspace_id = Some(task);
    if machine.is_some() {
        assert_eq!(steps.start_session(&launch).unwrap(), "s-1");
    }
    desktop.join().unwrap()
}

const CREATED: &str = r#"{"workspaceId":"w-1","setupReport":{"status":"pending","steps":[],"message":null},"setupHints":[]}"#;

#[test]
fn without_a_project_the_folder_is_named_after_the_request() {
    let calls = conversation_steps(None, vec![("/api/v1/conversations", 200, CREATED.into())]);
    let body: Value = serde_json::from_str(&calls[0].1).unwrap();
    assert_eq!(body["name"], "Corrija o login");
    assert_eq!(body["request"], "  Corrija o login\ncom testes");
}

#[test]
fn on_a_machine_its_session_starts_with_the_project_hidden_there() {
    let calls = conversation_steps(
        Some("m"),
        vec![
            ("/api/v1/machines/m/conversations", 200, CREATED.into()),
            (
                "/api/v1/machines/m/proxy/api/v1/conversations/w-1/folder",
                200,
                r#"{"rootPath":"/home/dcc/x","projectId":"dcc-conversation-9","files":0}"#.into(),
            ),
            (
                "/api/v1/machines/m/proxy/api/v1/sessions/start",
                200,
                r#"{"session":{"id":"s-1"}}"#.into(),
            ),
        ],
    );
    let start: Value = serde_json::from_str(&calls[2].1).unwrap();
    assert_eq!(start["projectId"], "dcc-conversation-9");
    assert_eq!(start["workspaceId"], "w-1");
}
