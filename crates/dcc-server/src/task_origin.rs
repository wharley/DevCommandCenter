//! Where a task came from: the turns that led an agent to open it, and the
//! Slack thread it was asked in. One reading wherever the task lives
//! (`GET /api/v1/tasks/:id/origin`).

use std::path::Path;

use dcc_core::domain::slack_thread::SlackThread;
use dcc_core::domain::task_origin::TaskOrigin;
use dcc_infra::db::SqliteSessionRepo;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskCameFrom {
    /// None: the person made the task.
    pub origin: Option<TaskOrigin>,
    pub thread: Option<SlackThread>,
}

pub fn read(db_path: &Path, task: &str) -> Result<TaskCameFrom, String> {
    let text = |error: dcc_core::CoreError| error.to_string();
    let repo = SqliteSessionRepo::open_read_only(db_path).map_err(text)?;
    Ok(TaskCameFrom {
        origin: repo.task_origin(task).map_err(text)?,
        thread: repo.task_slack_thread(task).map_err(text)?,
    })
}
