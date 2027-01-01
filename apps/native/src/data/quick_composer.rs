//! The quick composer's launch (`quick-composer/api.ts`, `launch.ts`): the
//! request (project, environment, provider, model, the prompt and its turn
//! options), and its journal in the desktop (`begin`, `checkpoint`). Intent
//! is saved before each step outside — create the task, start the
//! conversation, send — and an interrupted step is never replayed: the
//! prompt and what is known stay for the person. A task may run on a paired
//! machine: the journal stays here, the three steps happen there. What was
//! picked last is `quick_selection`.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::conversation::ThreadStart;
use super::desktop_api::{ApiError, CreateTaskRequest, DesktopApi, TurnOptions};
use super::machine_clone::Clonable;
use super::sse::{Body, SseFrames};
use super::tasks::Project;

/// `isolationMode`
pub const LOCAL: &str = "localDirect";
pub const WORKTREE: &str = "protectedWorktree";

/// The turn's options as sent (`ComposerSubmittedTurn.envelope`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Envelope {
    pub effort: Option<String>,
    pub approval_policy: Option<String>,
    pub plan_mode: bool,
    pub fast_mode: bool,
    pub tool_instructions: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Turn {
    pub raw_prompt: String,
    pub envelope: Envelope,
}

/// `QuickRequest`
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Request {
    /// "Sem projeto": no project below, a folder of its own.
    pub without_project: bool,
    /// The paired machine the task runs on; none is this computer.
    pub machine: Option<String>,
    /// Where that machine clones the project from, when it lacks it.
    pub clone_url: Option<String>,
    pub project_id: String,
    pub name: String,
    pub root_path: String,
    pub base_branch: String,
    pub isolation_mode: String,
    pub include_linked_folders: bool,
    pub provider_id: String,
    pub model_id: String,
    pub provider_runtime: Option<dcc_core::ports::provider::ProviderRuntimeConfig>,
    pub turn: Turn,
}

impl Request {
    /// The task's name: the prompt's first line, 80 characters at most.
    pub fn task_name(&self) -> String {
        self.turn
            .raw_prompt
            .trim()
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(80)
            .collect()
    }

    /// What `sendTurn` gets.
    pub fn turn_options(&self) -> TurnOptions {
        let envelope = &self.turn.envelope;
        TurnOptions {
            provider_id: Some(self.provider_id.clone()),
            model: Some(self.model_id.clone()),
            effort: envelope.effort.clone(),
            approval_policy: envelope.approval_policy.clone(),
            plan_mode: envelope.plan_mode,
            fast_mode: envelope.fast_mode,
            tool_instructions: envelope.tool_instructions.clone(),
            provider_runtime: self.provider_runtime.clone(),
        }
    }
}

/// `QuickLaunch`
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Launch {
    pub id: String,
    pub revision: u32,
    /// pending, creating, workspaceReady, starting, sessionReady, sending,
    /// completed or failed.
    pub phase: String,
    pub request: Request,
    pub workspace_id: Option<String>,
    pub session_id: Option<String>,
    pub error: Option<String>,
}

impl Launch {
    /// `newQuickLaunch`
    pub fn new(request: Request) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            revision: 0,
            phase: "pending".into(),
            request,
            ..Self::default()
        }
    }

    pub fn finished(&self) -> bool {
        matches!(self.phase.as_str(), "completed" | "failed")
    }
}

/// The steps outside, in order; each may fail.
pub trait Steps {
    fn begin(&self, launch: &Launch) -> Result<Launch, String>;
    fn checkpoint(&self, launch: &Launch) -> Result<Launch, String>;
    fn create_task(&self, launch: &Launch) -> Result<String, String>;
    fn start_session(&self, launch: &Launch) -> Result<String, String>;
    fn send(&self, launch: &Launch) -> Result<(), String>;
}

/// `executeQuickLaunch`: blocking; `progress` sees every saved state.
pub fn execute(initial: Launch, steps: &dyn Steps, progress: &mut dyn FnMut(&Launch)) -> Launch {
    let mut current = match steps.begin(&initial) {
        Ok(begun) => begun,
        Err(error) => {
            let failed = Launch {
                phase: "failed".into(),
                error: Some(error),
                ..initial
            };
            progress(&failed);
            return failed;
        }
    };
    progress(&current);
    if current.phase != "pending" {
        return current;
    }
    let mut checkpoint = |current: &mut Launch, phase: &str| -> Result<(), String> {
        let next = Launch {
            phase: phase.into(),
            revision: current.revision + 1,
            ..current.clone()
        };
        *current = steps.checkpoint(&next)?;
        progress(current);
        Ok(())
    };
    // Claimed outside the failure path: a losing run must not fail one
    // another run already claimed.
    if let Err(error) = checkpoint(&mut current, "creating") {
        return Launch {
            phase: "failed".into(),
            error: Some(error),
            ..current
        };
    }
    let run = |current: &mut Launch,
               checkpoint: &mut dyn FnMut(&mut Launch, &str) -> Result<(), String>|
     -> Result<(), String> {
        let workspace = steps.create_task(current)?;
        // The identities stay even when the checkpoint itself fails.
        current.workspace_id = Some(workspace);
        checkpoint(current, "workspaceReady")?;
        checkpoint(current, "starting")?;
        let session = steps.start_session(current)?;
        current.session_id = Some(session);
        checkpoint(current, "sessionReady")?;
        checkpoint(current, "sending")?;
        steps.send(current)?;
        checkpoint(current, "completed")
    };
    if let Err(error) = run(&mut current, &mut checkpoint) {
        let failed = Launch {
            phase: "failed".into(),
            revision: current.revision + 1,
            error: Some(error.clone()),
            ..current.clone()
        };
        match steps.checkpoint(&failed) {
            Ok(saved) => current = saved,
            // A lost answer may have moved the journal: never retry a
            // creation or a send to repair that.
            Err(_) => current = failed,
        }
        progress(&current);
    }
    current
}

/// The steps through the desktop.
pub struct DesktopSteps {
    pub api: DesktopApi,
    pub db_path: std::path::PathBuf,
}

fn message(error: ApiError) -> String {
    error.to_string()
}

impl DesktopSteps {
    /// The computer the task runs on.
    fn there(&self, request: &Request) -> DesktopApi {
        match &request.machine {
            Some(machine) => self.api.on_machine(machine),
            None => self.api.clone(),
        }
    }

    /// The project the machine lacks, as "Nova tarefa" clones it.
    fn clonable(request: &Request) -> Option<Clonable> {
        Some(Clonable {
            url: request.clone_url.clone()?,
            project: Project {
                id: String::new(),
                root_path: request.root_path.clone(),
                display_name: request.name.clone(),
                icon: None,
                color: None,
                pinned_at: None,
                project_id: request.project_id.clone(),
                name: request.name.clone(),
                base_branch: request.base_branch.clone(),
                missing: false,
            },
        })
    }
}

impl Steps for DesktopSteps {
    fn begin(&self, launch: &Launch) -> Result<Launch, String> {
        self.api.quick_launch("begin", launch).map_err(message)
    }

    fn checkpoint(&self, launch: &Launch) -> Result<Launch, String> {
        self.api.quick_launch("checkpoint", launch).map_err(message)
    }

    fn create_task(&self, launch: &Launch) -> Result<String, String> {
        let request = &launch.request;
        let name = request.task_name();
        if request.without_project {
            return self
                .api
                .start_conversation(request.machine.as_deref(), &name, &request.turn.raw_prompt)
                .map(|created| created.workspace_id)
                .map_err(message);
        }
        let task = CreateTaskRequest {
            project_id: request.project_id.clone(),
            workspace_root: request.root_path.clone(),
            base_branch: request.base_branch.clone(),
            worktree: request.isolation_mode == WORKTREE,
            include_linked_folders: request.include_linked_folders,
            bundle_name: name.clone(),
            name: Some(name),
        };
        let created = match (&request.machine, Self::clonable(request)) {
            (Some(machine), Some(project)) => self.api.clone_on_machine(machine, &project),
            (Some(machine), None) => self.api.create_machine_task(machine, &task),
            (None, _) => self.api.create_task(&task),
        }
        .map_err(message)?;
        Ok(created.workspace_id)
    }

    fn start_session(&self, launch: &Launch) -> Result<String, String> {
        let workspace = launch.workspace_id.as_deref().unwrap_or_default();
        let request = &launch.request;
        let start = match &request.machine {
            Some(_) if request.without_project => self
                .there(request)
                .conversation_start(workspace)
                .map_err(message)?,
            // The task is in the machine's database, and is of one project.
            Some(_) => ThreadStart {
                workspace_id: workspace.to_string(),
                project_id: request.project_id.clone(),
                additional_workspace_ids: Vec::new(),
                name: None,
                auto_named: request.clone_url.is_some(),
            },
            // From the task as saved, so a resumed launch finds the same projects.
            None => super::conversation::thread_start_for(&self.db_path, workspace)
                .map_err(|error| error.to_string())?,
        };
        let (there, title) = (self.there(request), request.task_name());
        let session = there
            .start_thread(
                &start,
                &request.provider_id,
                Some(&request.model_id),
                Some(&title),
            )
            .map_err(message)?;
        // A clone names its task by itself; the conversation is what matters.
        if request.clone_url.is_some() {
            let _ = there.apply_task_title(&session, workspace, &title);
        }
        Ok(session)
    }

    fn send(&self, launch: &Launch) -> Result<(), String> {
        let session = launch.session_id.as_deref().unwrap_or_default();
        let request = &launch.request;
        self.there(request)
            .send_turn(
                session,
                &request.turn.raw_prompt,
                None,
                &request.turn_options(),
            )
            .map_err(message)
    }
}

/// `quick_composer_status`'s launch.
pub fn launch_of(status: &Value) -> Option<Launch> {
    serde_json::from_value(status.get("launch")?.clone()).ok()
}

/// The key's presses (`toggle` frames); `None` once the stream ends.
pub struct Toggles {
    body: Body,
    frames: SseFrames,
}

impl Iterator for Toggles {
    type Item = ();

    fn next(&mut self) -> Option<()> {
        use std::io::Read;
        let mut buffer = [0u8; 4096];
        loop {
            while let Some((name, _)) = self.frames.next_frame() {
                if name == "toggle" {
                    return Some(());
                }
            }
            match self.body.read(&mut buffer) {
                Ok(0) | Err(_) => return None,
                Ok(read) => self.frames.feed(&buffer[..read]),
            }
        }
    }
}

impl DesktopApi {
    fn quick_launch(&self, step: &str, launch: &Launch) -> Result<Launch, ApiError> {
        let value = self.post(&format!("/api/v1/quick-composer/{step}"), &json!(launch))?;
        serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
    }

    /// `quick_composer_status` as it comes (the launch is in it).
    pub fn quick_composer_raw(&self) -> Result<Value, ApiError> {
        self.get("/api/v1/quick-composer/status")
    }

    /// While this app listens, the key opens its quick composer.
    pub fn quick_composer_toggles(&self) -> Result<Toggles, ApiError> {
        let (reader, chunked) = self.open_stream(
            "/api/v1/quick-composer/stream",
            std::time::Duration::from_secs(45),
        )?;
        Ok(Toggles {
            body: Body::new(reader, chunked),
            frames: SseFrames::default(),
        })
    }
}

#[cfg(test)]
#[path = "quick_composer_tests.rs"]
mod tests;
