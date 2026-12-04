use dcc_server::daemon_client::{
    default_app_data_dir, ensure_daemon_version, rpc_with_info, sidecar_binary_candidates,
    sidecar_command, DaemonRuntimeInfo,
};
use serde_json::Value;
use std::path::PathBuf;

fn locate_sidecar_binary() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    let binary_names = sidecar_binary_candidates();
    if let Ok(current_exe) = std::env::current_exe() {
        if let Some(parent) = current_exe.parent() {
            for name in &binary_names {
                candidates.push(parent.join(name));
            }
            if let Some(grand_parent) = parent.parent() {
                for name in &binary_names {
                    candidates.push(grand_parent.join(name));
                }
            }
        }
    }
    candidates.into_iter().find(|candidate| candidate.exists())
}

/// Reuses any healthy daemon: a `dcc mcp` left running from an older bundle
/// must not fight the app over which build of dccd runs. The app replaces a
/// daemon of another build when it starts.
fn ensure_daemon_running() -> Result<DaemonRuntimeInfo, String> {
    let app_data_dir = default_app_data_dir();
    let db_path = app_data_dir.join("database.sqlite");
    ensure_daemon_version(
        None,
        &db_path,
        &app_data_dir,
        sidecar_command(locate_sidecar_binary()),
    )
}

fn call_daemon(method: &str, params: Value) -> Result<Value, String> {
    let info = ensure_daemon_running()?;
    rpc_with_info(&info, method, params)
}

fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
    );
}

fn print_usage() {
    eprintln!("Uso:");
    eprintln!("  dcc daemon status");
    eprintln!("  dcc daemon tasks");
    eprintln!("  dcc daemon run <project-id> <task-id>");
    eprintln!("  dcc daemon attach <project-id> <task-id>");
    eprintln!("  dcc daemon detach <project-id> <task-id>");
    eprintln!("  dcc mcp   (servidor MCP do plugin do DCC, por stdio)");
    eprintln!("  dcc hook   (hook do Claude Code/Codex: JSON na entrada)");
    eprintln!("  dcc project [--cwd <pasta>]   (o projeto do DCC de uma pasta)");
    eprintln!("  dcc serve   (o servidor inteiro, sem tela, até SIGTERM ou Ctrl-C)");
    eprintln!("  dcc serve --plugin   (só o que o plugin do Claude Code/Codex usa)");
}

fn main() {
    let mut args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.is_empty() {
        print_usage();
        std::process::exit(1);
    }

    match args.remove(0).as_str() {
        "daemon" => {
            if args.is_empty() {
                print_usage();
                std::process::exit(1);
            }
            let subcommand = args.remove(0);
            let result = match subcommand.as_str() {
                "status" => call_daemon("daemon.getStatus", serde_json::json!({})),
                "tasks" => call_daemon("daemon.listTasks", serde_json::json!({})),
                "run" if args.len() >= 2 => call_daemon(
                    "daemon.runTask",
                    serde_json::json!({ "projectId": args[0].clone(), "taskId": args[1].clone() }),
                ),
                "attach" if args.len() >= 2 => call_daemon(
                    "daemon.attachTask",
                    serde_json::json!({ "projectId": args[0].clone(), "taskId": args[1].clone() }),
                ),
                "detach" if args.len() >= 2 => call_daemon(
                    "daemon.detachTask",
                    serde_json::json!({ "projectId": args[0].clone(), "taskId": args[1].clone() }),
                ),
                _ => {
                    print_usage();
                    std::process::exit(1);
                }
            };

            match result {
                Ok(value) => print_json(&value),
                Err(error) => {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
            }
        }
        "mcp" => {
            let context = dcc_server::plugin_mcp::McpContext::from_environment();
            if let Err(error) = dcc_server::plugin_mcp::serve(&context) {
                eprintln!("{error}");
                std::process::exit(1);
            }
        }
        "hook" => {
            // `dcc hook`: a hook of Claude Code or Codex, its JSON on stdin.
            // It never fails the session: on any error it says nothing.
            let mut input = String::new();
            let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut input);
            let Ok(input) = serde_json::from_str::<serde_json::Value>(&input) else {
                return;
            };
            let output = std::panic::catch_unwind(|| {
                let host = dcc_server::plugin_hooks::EnvironmentHost::default();
                dcc_server::plugin_hooks::handle(&input, &host)
            });
            if let Ok(Some(output)) = output {
                println!("{output}");
            }
        }
        "project" => {
            // `dcc project [--cwd <folder>]`: the DCC project of a folder.
            let cwd = match args.as_slice() {
                [] => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
                [flag, folder] if flag == "--cwd" => PathBuf::from(folder),
                _ => {
                    print_usage();
                    std::process::exit(1);
                }
            };
            let db_path = dcc_server::plugin_project::default_db_path();
            let found = dcc_server::plugin_project::folder_project(&cwd, &db_path);
            print_json(&dcc_server::plugin_project::folder_project_json(&found));
        }
        "serve" => {
            let mut options = dcc_server::headless_host::ServeOptions::from_environment();
            options.plugin = args.iter().any(|arg| arg == "--plugin");
            if let Err(error) = dcc_server::headless_host::serve(options) {
                eprintln!("[DCC] {error}");
                std::process::exit(1);
            }
        }
        _ => {
            print_usage();
            std::process::exit(1);
        }
    }
}
