//! The pull request cards under a task of the team's conversation, on the
//! phone ("Abrir PR?", "Fazer merge?"): the person's answers, the same ones
//! the desktop's cards read (`dcc_tauri::pr_asks`, one copy in the app's
//! process), and whether the task's agent delivers by itself where it was
//! granted ("Entregar sem perguntar": no "Abrir PR?" then). What the cards
//! ask is the phone's to decide from the task's delivery; what they do
//! goes through the delivery routes. Only a tap answers.

use super::*;
use dcc_core::domain::workspace::WorkspaceId;
use dcc_core::ports::WorkspaceRepo;
use dcc_infra::db::SqliteWorkspaceRepo;
use dcc_tauri::pr_asks::{self, Answer};

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(super) struct AskQuery {
    /// The agent that opened the task.
    #[serde(default)]
    agent_id: Option<String>,
    /// When its turn ended (the answer that reported it).
    #[serde(default)]
    ended_at: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AnswerInput {
    answer: String,
    /// The pull request a merge answer is about; none for "Abrir PR".
    #[serde(default)]
    number: Option<u32>,
}

fn file(backend: &HttpBackend) -> std::path::PathBuf {
    backend
        .workspace
        .db_path
        .parent()
        .map(|dir| dir.join(pr_asks::FILE))
        .unwrap_or_else(|| std::path::PathBuf::from(pr_asks::FILE))
}

/// The branch checked out at `root`, read from git's own files: a
/// worktree's `.git` names its directory, whose `HEAD` names the branch.
fn checked_out_branch(root: &std::path::Path) -> Option<String> {
    let dot_git = root.join(".git");
    let git_dir = if dot_git.is_dir() {
        dot_git
    } else {
        let pointer = std::fs::read_to_string(&dot_git).ok()?;
        let dir = std::path::PathBuf::from(pointer.trim().strip_prefix("gitdir:")?.trim());
        if dir.is_absolute() {
            dir
        } else {
            root.join(dir)
        }
    };
    let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    head.trim()
        .strip_prefix("ref: refs/heads/")
        .map(str::to_string)
        .filter(|branch| !branch.is_empty())
}

/// `{ship, merges: [{number, answer}], deliversItself}` for the task.
pub(super) fn ask_json(asks: &pr_asks::PrAsks, task_id: &str, delivers_itself: bool) -> Value {
    let ship = asks
        .answer(task_id, None)
        .map(|answered| answered.answer.key());
    let merges: Vec<Value> = asks
        .of_task(task_id)
        .filter_map(|answered| {
            answered
                .number
                .map(|number| json!({ "number": number, "answer": answered.answer.key() }))
        })
        .collect();
    json!({ "ship": ship, "merges": merges, "deliversItself": delivers_itself })
}

/// `GET /api/v1/mobile/workspaces/:id/pr-ask?agentId=&endedAt=`
pub(super) async fn read(
    State(backend): State<Arc<HttpBackend>>,
    Path(workspace_id): Path<String>,
    Query(query): Query<AskQuery>,
) -> Result<Json<Value>, HttpApiError> {
    let delivers_itself = match (query.agent_id.as_deref(), query.ended_at.as_deref()) {
        (Some(agent), Some(ended)) => {
            let repo = SqliteWorkspaceRepo::open(&backend.workspace.db_path)
                .map_err(|error| HttpApiError::internal(error.to_string()))?;
            let project = repo
                .get_workspace(&WorkspaceId(workspace_id.clone()))
                .await
                .map_err(|error| HttpApiError::internal(error.to_string()))?
                .map(|workspace| workspace.project_id.0);
            let app_data = backend
                .workspace
                .db_path
                .parent()
                .map(|dir| dir.to_path_buf());
            match (project, app_data) {
                (Some(project), Some(dir)) => {
                    dcc_tauri::agent_triggers::AgentTriggers::load(dir.join("agent-triggers.json"))
                        .may_deliver(agent, &project, ended)
                        // One that could not go is the person's to open.
                        && !crate::agent_notices::delivery_failed(&dir, &workspace_id, ended)
                }
                _ => false,
            }
        }
        _ => false,
    };
    let path = file(&backend);
    Ok(Json(pr_asks::read(&path, |asks| {
        ask_json(asks, &workspace_id, delivers_itself)
    })))
}

/// `POST /api/v1/mobile/workspaces/:id/pr-ask` `{answer, number?}`
pub(super) async fn answer(
    State(backend): State<Arc<HttpBackend>>,
    Path(workspace_id): Path<String>,
    Json(input): Json<AnswerInput>,
) -> Result<Json<Value>, HttpApiError> {
    let answer = Answer::from_key(&input.answer)
        .ok_or_else(|| HttpApiError::BadRequest(format!("unknown answer {}", input.answer)))?;
    // The branch as the worktree has it now, for when the task is completed.
    let branch = match SqliteWorkspaceRepo::open(&backend.workspace.db_path) {
        Ok(repo) => repo
            .get_workspace(&WorkspaceId(workspace_id.clone()))
            .await
            .ok()
            .flatten()
            .and_then(|workspace| workspace.worktree_path)
            .and_then(|root| checked_out_branch(std::path::Path::new(&root))),
        Err(_) => None,
    };
    let path = file(&backend);
    pr_asks::put(&path, &workspace_id, input.number, answer, branch);
    Ok(Json(pr_asks::read(&path, |asks| {
        ask_json(asks, &workspace_id, false)
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cards_read_every_answer_about_the_task() {
        let mut asks = pr_asks::PrAsks::default();
        asks.put("w1", None, Answer::Opened, None);
        asks.put("w1", Some(214), Answer::NotNow, None);
        asks.put("w2", None, Answer::NotNow, None);
        let value = ask_json(&asks, "w1", true);
        assert_eq!(value["ship"], "opened");
        assert_eq!(
            value["merges"],
            json!([{ "number": 214, "answer": "notNow" }])
        );
        assert_eq!(value["deliversItself"], true);
        assert_eq!(ask_json(&asks, "w3", false)["ship"], Value::Null);
    }

    #[test]
    fn the_branch_is_read_from_the_worktree_git_points_to() {
        let dir = tempfile::tempdir().unwrap();
        let git_dir = dir.path().join("repo/.git/worktrees/w1");
        std::fs::create_dir_all(&git_dir).unwrap();
        std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/dcc/fix/404\n").unwrap();
        let worktree = dir.path().join("w1");
        std::fs::create_dir_all(&worktree).unwrap();
        std::fs::write(
            worktree.join(".git"),
            format!("gitdir: {}\n", git_dir.display()),
        )
        .unwrap();
        assert_eq!(
            checked_out_branch(&worktree).as_deref(),
            Some("dcc/fix/404")
        );
        // A detached head names no branch.
        std::fs::write(git_dir.join("HEAD"), "a41f9c2e\n").unwrap();
        assert_eq!(checked_out_branch(&worktree), None);
        assert_eq!(checked_out_branch(&dir.path().join("none")), None);
    }
}
