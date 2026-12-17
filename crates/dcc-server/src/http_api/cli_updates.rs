//! `GET /api/v1/cli-updates`: which of this machine's agent CLIs have a
//! newer release (`dcc_providers::cli_updates`), for the DCC that reaches
//! it to show in Provedores "em [máquina]" and update there, in a shell of
//! this machine the person watches; with every agent CLI's version and the
//! folder it runs from. Only a paired desktop asks it.

use super::*;

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/cli-updates", get(list))
}

async fn list() -> Json<Value> {
    let (updates, installed) = tokio::join!(
        dcc_providers::cli_updates::check_all(),
        dcc_providers::cli_updates::installed_all()
    );
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    Json(answer(updates, installed, home.as_deref()))
}

/// The folder a CLI runs from, the home spelled `~`.
fn folder(path: &std::path::Path, home: Option<&std::path::Path>) -> String {
    let folder = path.parent().unwrap_or(path);
    match home.and_then(|home| folder.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => folder.display().to_string(),
    }
}

fn answer(
    updates: Vec<dcc_providers::cli_updates::CliUpdate>,
    installed: Vec<dcc_providers::cli_updates::Installed>,
    home: Option<&std::path::Path>,
) -> Value {
    let installed: Vec<Value> = installed
        .into_iter()
        .map(|cli| {
            json!({
                "providerId": cli.provider_id,
                "version": cli.version,
                "folder": folder(&cli.path, home),
            })
        })
        .collect();
    let updates: Vec<Value> = updates
        .into_iter()
        .map(|update| {
            json!({
                "providerId": update.provider_id,
                "installed": update.installed,
                "latest": update.latest,
                "terminalCommand": update.terminal_command,
            })
        })
        .collect();
    json!({ "updates": updates, "installed": installed })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_says_what_runs_to_take_it() {
        let value = answer(vec![dcc_providers::cli_updates::CliUpdate {
            provider_id: "codex".into(),
            installed: "0.172.0".into(),
            latest: "0.173.0".into(),
            action: None,
            terminal_command: "npm install -g @openai/codex@latest".into(),
        }], vec![dcc_providers::cli_updates::Installed {
            provider_id: "claude_code".into(),
            version: "2.1.348".into(),
            path: "/home/dcc/.local/bin/claude".into(),
        }], Some(std::path::Path::new("/home/dcc")));
        assert_eq!(value["installed"][0]["version"], "2.1.348");
        assert_eq!(value["installed"][0]["folder"], "~/.local/bin");
        assert_eq!(value["updates"][0]["providerId"], "codex");
        assert_eq!(value["updates"][0]["latest"], "0.173.0");
        assert_eq!(
            value["updates"][0]["terminalCommand"],
            "npm install -g @openai/codex@latest"
        );
    }
}
