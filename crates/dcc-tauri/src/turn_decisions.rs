//! The team's decisions (`.devcommandcenter/decisions/`) reach a task's
//! turns through the project's memory: before a turn, the decisions its
//! checkout reads are put in the memory as pages, so the turn's recall
//! brings the one its prompt is about. It runs beside the turn, never in its
//! way; unchanged decisions are not written again
//! (`dcc_infra::project_decisions::remember_decisions`).

use dcc_infra::ai_memory::AiMemoryConfig;
use std::path::PathBuf;

use dcc_infra::project_decisions::{decisions_source, remember_decisions};

/// Starts putting the checkout's decisions in the project's memory, and
/// taking out the page of one whose file is gone. `record_dir` keeps which
/// pages were written, shared with the plugin's backend on this machine.
pub(crate) fn remember_for_turn(
    project_id: &str,
    checkout: &str,
    project_root: &str,
    record_dir: PathBuf,
) {
    let source = decisions_source(checkout, project_root).to_string();
    let Some(config) = AiMemoryConfig::from_env_for_project(project_id)
        .map(|config| config.with_timeout(std::time::Duration::from_secs(5)))
    else {
        return;
    };
    tokio::spawn(async move {
        if let Err(error) = remember_decisions(config, &source, &record_dir).await {
            eprintln!("[DCC] team decisions not put in the memory: {error}");
        }
    });
}
