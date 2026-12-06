//! The DCC backend without a UI: the HTTP API and its routes, the relay and
//! pairing, the daemon and its client, the ai-memory sidecar and keep-awake.
//! The desktop hosts it today; the native app will host the same one.

// The HTTP API's endpoint index is one `json!` literal past the default depth.
#![recursion_limit = "256"]

pub mod agent_memory_tools;
pub mod agent_proposal_tool;
pub mod agent_requests;
pub mod agent_tool_access;
mod ai_memory_auth;
pub mod ai_memory_sidecar;
pub mod browser_agent_requests;
pub mod browser_commands;
pub mod browser_input;
pub mod browser_mcp_bridge;
pub mod command_api;
pub mod computer_action_points;
pub mod computer_use_commands;
pub mod daemon_client;
pub mod daemon_runtime;
pub mod database;
pub mod decision_provider_settings;
pub mod delta_compaction_worker;
pub mod desktop_agent_requests;
pub mod device_tools;
pub mod embedded_http;
pub mod headless_host;
mod hidden_tools;
pub mod host;
pub mod http_api;
pub mod http_auth;
pub mod http_config;
pub mod http_rpc_handler;
pub mod keep_awake;
pub mod machine_link;
pub mod machine_mirror;
pub mod machines;
pub mod menu_bar_snapshot;
pub mod named_events;
pub mod open_task_tool;
pub mod overview_own_tasks;
pub mod change_tool;
pub mod grant_tool;
pub mod help_tool;
pub mod overview_tool;
pub mod team_state_tool;
pub mod pairing;
pub mod plugin_activity;
pub mod plugin_backend;
pub mod plugin_decision_add;
pub mod plugin_diff;
pub mod plugin_hooks;
pub mod plugin_mcp;
pub mod plugin_memory_relevance;
pub mod plugin_memory_tools;
pub mod plugin_project;
pub mod plugin_review_tool;
pub mod plugin_rules;
pub mod plugin_rules_add;
pub mod plugin_serve_mark;
pub mod plugin_status_tool;
pub mod plugin_turns;
pub mod plugin_welcome;
pub mod prompt_attachments;
pub mod quick_composer_journal;
pub mod remote_connector;
pub mod remote_push;
pub(crate) mod remote_terminals;
pub mod review_tools;
pub mod github_tool;
pub mod github_tool_repo;
pub mod routine_tools;
pub mod runtime;
pub mod shell_env;
pub mod source_tools;
pub mod reply_tools;
pub mod terminals;
