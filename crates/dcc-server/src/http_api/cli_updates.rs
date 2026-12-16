//! `GET /api/v1/cli-updates`: which of this machine's agent CLIs have a
//! newer release (`dcc_providers::cli_updates`), for the DCC that reaches
//! it to show in Provedores "em [máquina]" and update there, in a shell of
//! this machine the person watches. Only a paired desktop asks it.

use super::*;

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/cli-updates", get(list))
}

async fn list() -> Json<Value> {
    Json(answer(dcc_providers::cli_updates::check_all().await))
}

fn answer(updates: Vec<dcc_providers::cli_updates::CliUpdate>) -> Value {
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
    json!({ "updates": updates })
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
        }]);
        assert_eq!(value["updates"][0]["providerId"], "codex");
        assert_eq!(value["updates"][0]["latest"], "0.173.0");
        assert_eq!(
            value["updates"][0]["terminalCommand"],
            "npm install -g @openai/codex@latest"
        );
    }
}
