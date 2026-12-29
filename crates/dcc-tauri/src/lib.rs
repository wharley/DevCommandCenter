pub mod agent_chain_parallel;
pub mod agent_chain_runtime;
mod agent_chain_tasks;
pub mod agent_chain_work;
mod agent_forge_account;
pub mod agent_pass_claims;
pub mod agent_task_queue;
pub mod agent_conversation_start;
pub mod agent_task;
pub mod agent_triggers;
pub(crate) mod antigravity_account_state;
pub mod antigravity_installation;
pub mod app_events;
pub mod check_ins;
pub mod commands;
pub mod connector_access;
pub mod connector_gateway;
pub mod conversation_rewind;
pub(crate) use dcc_infra::delegation_apply;
mod delegation_clock;
mod delegation_effort;
mod delegation_follow_up;
pub mod delegation_isolated;
pub mod delegation_questions;
pub mod delegation_runtime;
pub mod delivery_failure;
mod ephemeral_reply;
pub mod device_routing;
pub mod git;
pub mod guarded_undo_runtime;
pub mod mcp_connect;
pub mod native_connectors;
pub mod pr_asks;
pub mod process_runtime_registry;
pub mod provider_delta_coalescer;
pub mod rt;
pub mod connector_request;
pub mod reopen_stopped;
pub mod reply_send;
pub mod state;
pub mod task_gate;
pub mod task_shipped;
pub mod task_answer;
pub mod task_group;
mod task_same_work;
mod task_finished;
mod turn_decisions;
mod turn_exclude;
mod turn_rules;
mod turn_skills;
mod task_adoption;
mod agent_task_policy;
pub mod terminal_arbiter;
pub mod turn_review;
pub mod usage_limit_resume;
pub mod workspace_setup;

// Capture-v2 adapters are intentionally compile-time gated and are not part
// of the terminal lifecycle yet. Keep their thread-safety contract explicit
// without coupling the process runtime to adapter internals.
#[cfg(all(target_os = "macos", feature = "guarded-undo-capture-v2"))]
#[allow(dead_code)]
fn _capture_v2_send_sync_assertions() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<dcc_infra::guarded_undo::macos_root::MacWorkspaceRoot>();
    assert_send_sync::<dcc_infra::guarded_undo::macos_store::MacArtifactStoreLease>();
    assert_send_sync::<dcc_infra::guarded_undo::macos_store::MacArtifactStore>();
}
