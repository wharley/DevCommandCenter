//! `dcc_diagnostics`: what the language servers of DCC's editor say is
//! wrong in the session's checkout (B6). The native app answers through
//! [`DiagnosticsHost`]: it re-reads from disk the open files with no unsaved
//! edit, waits for the servers to settle and lists their errors. Only
//! servers the editor already runs answer; this never starts one.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use dcc_core::domain::session::{Session, SessionId};
use dcc_core::domain::workspace::Workspace;
use dcc_core::ports::{SessionRepo, WorkspaceRepo};
use dcc_tauri::state::SessionCommandState;
use serde::Deserialize;
use serde_json::{json, Value};

pub const DIAGNOSTICS_TOOL: &str = "dcc_diagnostics";
/// Settling takes a few seconds at most.
const RPC_TIMEOUT: Duration = Duration::from_secs(20);

pub type DiagnosticsFuture = Pin<Box<dyn Future<Output = Result<String, String>> + Send>>;

/// What the native app does for `dcc_diagnostics`.
pub trait DiagnosticsHost: Send + Sync {
    /// The report for the checkout at `dir`; `path` (relative to it)
    /// narrows it to one file.
    fn diagnostics(&self, dir: String, path: Option<String>) -> DiagnosticsFuture;
}

static HOST: OnceLock<Arc<dyn DiagnosticsHost>> = OnceLock::new();

/// The native app's editor servers, once it registers them.
pub fn register_diagnostics_host(host: Arc<dyn DiagnosticsHost>) {
    let _ = HOST.set(host);
}

pub fn is_diagnostics_tool(name: &str) -> bool {
    name == DIAGNOSTICS_TOOL
}

pub fn rpc_timeout(request: &Value) -> Option<Duration> {
    (request.get("method").and_then(Value::as_str) == Some("tools/call")
        && request.pointer("/params/name").and_then(Value::as_str) == Some(DIAGNOSTICS_TOOL))
    .then_some(RPC_TIMEOUT)
}

/// Listed only where the app has an editor, or a desktop's editor follows
/// this machine (`lsp_host`).
pub fn tools() -> Vec<Value> {
    if HOST.get().is_none() && !crate::lsp_host::has_editor() {
        return Vec::new();
    }
    vec![definition()]
}

pub fn definition() -> Value {
    json!({
        "name": DIAGNOSTICS_TOOL,
        "description": "The errors and warnings the language servers of the DCC editor report for this task's checkout (TypeScript, Rust, Python...), as the files are on disk now: path:line:column, severity, code and message. Only servers already running answer (DCC starts one when the person opens a file of that language in its editor; this never starts one), and most report only the files open there. Call it after editing to see what you left broken; it is no substitute for the project's own checks (tsc, cargo check, tests). path narrows it to one file, relative to the checkout.",
        "inputSchema": {
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "path": {"type": "string", "minLength": 1, "maxLength": 1024, "description": "A file relative to the checkout, e.g. src/billing.ts."}
            }
        },
        "annotations": {"readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false}
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    path: Option<String>,
}

fn parse(arguments: &Option<Value>) -> Option<Args> {
    serde_json::from_value(arguments.clone().unwrap_or_else(|| json!({}))).ok()
}

pub fn call_is_well_formed(arguments: &Option<Value>) -> bool {
    parse(arguments).is_some_and(|args| {
        args.path
            .is_none_or(|path| !path.trim().is_empty() && path.len() <= 1024)
    })
}

fn text(message: String, is_error: bool) -> Value {
    json!({"content": [{"type": "text", "text": message}], "isError": is_error})
}

/// Where the session's agent works: its own folder, else the task's
/// worktree, else the project's root (as the session starts).
pub fn working_directory(session: &Session, workspace: &Workspace) -> String {
    let set = |value: &Option<String>| value.clone().filter(|value| !value.trim().is_empty());
    set(&session.working_directory_override)
        .or_else(|| set(&workspace.worktree_path))
        .unwrap_or_else(|| workspace.root_path.clone())
}

/// A path the agent gave, relative to the checkout.
fn relative_path(dir: &str, path: &str) -> String {
    let path = path.trim();
    let dir = dir.trim_end_matches('/');
    path.strip_prefix(dir)
        .and_then(|rest| rest.strip_prefix('/'))
        .unwrap_or(path)
        .trim_start_matches("./")
        .to_string()
}

pub async fn dispatch(
    sessions: &SessionCommandState,
    session_id: &str,
    arguments: Option<Value>,
) -> Value {
    // A machine: the editor of the desktop that follows it.
    if HOST.get().is_none() && crate::lsp_host::has_editor() {
        let host = crate::lsp_host::MachineEditor;
        return answer(&host, sessions, session_id, arguments).await;
    }
    let Some(host) = HOST.get() else {
        return text("The DCC editor is not available here.".into(), true);
    };
    answer(host.as_ref(), sessions, session_id, arguments).await
}

async fn answer(
    host: &dyn DiagnosticsHost,
    sessions: &SessionCommandState,
    session_id: &str,
    arguments: Option<Value>,
) -> Value {
    let Some(args) = parse(&arguments) else {
        return text("invalid arguments".into(), true);
    };
    let session = match SessionRepo::get_session(sessions, &SessionId(session_id.to_string())).await
    {
        Ok(Some(session)) => session,
        _ => return text("This session is not known to DCC.".into(), true),
    };
    // The sessions' state keeps no tasks: the database does.
    let workspace = match dcc_infra::db::SqliteWorkspaceRepo::open(sessions.database_file()) {
        Ok(repo) => WorkspaceRepo::get_workspace(&repo, &session.workspace_id).await,
        Err(error) => Err(error),
    };
    let workspace = match workspace {
        Ok(Some(workspace)) => workspace,
        _ => return text("This session's task is not known to DCC.".into(), true),
    };
    let dir = working_directory(&session, &workspace);
    let path = args.path.map(|path| relative_path(&dir, &path));
    match host.diagnostics(dir, path).await {
        Ok(report) => text(report, false),
        Err(error) => text(error, true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_optional_path_is_well_formed() {
        assert_eq!(definition()["annotations"]["readOnlyHint"], true);
        assert!(call_is_well_formed(&None));
        assert!(call_is_well_formed(&Some(json!({}))));
        assert!(call_is_well_formed(&Some(json!({"path": "src/a.ts"}))));
        assert!(!call_is_well_formed(&Some(json!({"path": " "}))));
        assert!(!call_is_well_formed(&Some(json!({"file": "a.ts"}))));
        assert!(!call_is_well_formed(&Some(json!({"path": 3}))));
    }

    #[test]
    fn a_path_is_made_relative_to_the_checkout() {
        assert_eq!(relative_path("/w/app/", "/w/app/src/a.ts"), "src/a.ts");
        assert_eq!(relative_path("/w/app", "./src/a.ts"), "src/a.ts");
        assert_eq!(relative_path("/w/app", "src/a.ts"), "src/a.ts");
        assert_eq!(
            relative_path("/w/app", "/w/application/a.ts"),
            "/w/application/a.ts"
        );
    }

    struct Fake(std::sync::Mutex<Vec<(String, Option<String>)>>);

    impl DiagnosticsHost for Fake {
        fn diagnostics(&self, dir: String, path: Option<String>) -> DiagnosticsFuture {
            self.0.lock().unwrap().push((dir, path));
            Box::pin(async { Ok("1 error, 0 warnings (vtsls; 1 file open in the editor):".into()) })
        }
    }

    #[tokio::test]
    async fn a_session_asks_about_its_task_worktree() {
        use dcc_core::domain::project::ProjectId;
        use dcc_core::domain::session::SessionState;
        use dcc_core::domain::workspace::{WorkspaceId, WorkspaceState};

        let temp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(temp.path()).unwrap();
        let sessions =
            SessionCommandState::new_headless(root.join("sessions.sqlite"), root.join("app-data"));
        let repo = dcc_infra::db::SqliteWorkspaceRepo::open(sessions.database_file()).unwrap();
        repo.save_workspace(&Workspace {
            id: WorkspaceId("ws".into()),
            project_id: ProjectId("project".into()),
            name: None,
            root_path: "/w/app".into(),
            base_branch: "main".into(),
            worktree_path: Some("/w/trees/one".into()),
            source: None,
            state: WorkspaceState::Ready,
            setup_report: None,
            pinned_at: None,
            snoozed_until: None,
            reopened_at: None,
            created_at: "2026-12-08T00:00:00Z".into(),
            updated_at: "2026-12-08T00:00:00Z".into(),
        })
        .await
        .unwrap();
        SessionRepo::save_session(
            &sessions,
            &Session {
                id: SessionId("s1".into()),
                project_id: ProjectId("project".into()),
                workspace_id: WorkspaceId("ws".into()),
                additional_workspace_ids: Vec::new(),
                provider_id: "codex".into(),
                model: None,
                provider_runtime: None,
                working_directory_override: None,
                state: SessionState::Active,
                created_at: "2026-12-08T00:00:00Z".into(),
                updated_at: "2026-12-08T00:00:00Z".into(),
            },
        )
        .await
        .unwrap();
        let host = Fake(Default::default());

        let response = answer(
            &host,
            &sessions,
            "s1",
            Some(json!({"path": "/w/trees/one/src/a.ts"})),
        )
        .await;
        assert_eq!(response["isError"], false, "{response}");
        assert_eq!(
            host.0.lock().unwrap().as_slice(),
            [("/w/trees/one".to_string(), Some("src/a.ts".to_string()))]
        );
        let unknown = answer(&host, &sessions, "nope", None).await;
        assert_eq!(unknown["isError"], true);
    }

    #[test]
    fn its_rpc_gets_its_own_time() {
        let call = json!({"method": "tools/call", "params": {"name": DIAGNOSTICS_TOOL}});
        assert_eq!(rpc_timeout(&call), Some(RPC_TIMEOUT));
        assert_eq!(rpc_timeout(&json!({"method": "tools/list"})), None);
    }
}
