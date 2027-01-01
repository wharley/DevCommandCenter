pub mod ai_memory;
pub mod ai_memory_pages;
pub mod ai_memory_relevance;
pub mod ai_memory_search;
pub mod always_on;
pub mod attachment_folder;
pub mod connector_icon;
pub mod consult_clone;
pub mod conversation_code;
pub mod conversation_folder;
pub mod kept_clone;
pub mod credential_file_store;
pub mod credential_store;
pub mod db;
pub mod browser_local_storage;
pub mod browser_sessions;
pub mod editor_launch;
pub mod delegation_apply;
pub mod decision_context;
pub mod decision_provider;
pub mod events;
pub mod feedback;
pub mod fs;
pub mod forge;
pub mod git;
pub mod git_history;
pub mod lsp;
pub mod machine_audio;
pub mod workspace_actions;
pub mod workspace_cleanup;
pub mod workspace_deletion;
pub mod workspace_file_preview;
pub mod workspace_git;
pub mod workspace_search;
pub mod workspace_env;
pub mod worktree_include;
pub mod worktree_deps;
pub mod git_access;
mod git_command;
mod git_transfer;
mod git_parsing;
#[cfg(feature = "guarded-undo-capture-v2")]
pub mod guarded_undo;
pub mod mcp_db;
pub mod mcp_gateway;
pub mod mcp_oauth;
pub mod mcp_probe;
pub mod memory_exchange;
pub mod mission_specs;
pub mod native_mcp;
pub mod notes;
mod own_commits;
pub mod past_sessions;
pub mod process;
pub mod project_actions;
pub mod project_decisions;
pub mod project_folders;
pub mod project_rules;
pub mod project_testing;
pub mod test_accounts;
pub mod test_environments;
pub mod test_pass;
pub mod totp;
pub mod prompt_attachments;
pub mod quiet_repo;
pub mod runtime_owner;
pub mod skills;
pub mod task_checkout;
pub mod skills_context;
pub mod usage_limit_settings;
pub mod usage_logs;
mod repo_config;
mod workspace_setup_plan;

pub const PHASE_0A_MODULES: [&str; 7] = [
    "db",
    "events",
    "fs",
    "git",
    "process",
    "repo_config",
    "workspace_setup_plan",
];
