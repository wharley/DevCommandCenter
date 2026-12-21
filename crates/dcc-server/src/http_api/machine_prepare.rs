//! `POST /api/v1/machine/prepare` and `GET` (`crate::machine_prepare`): the
//! paired desktop asks this machine to install the agents it uses and to
//! take its git name and e-mail; this machine does it on its own and
//! answers how far it got. Only the operator and a paired desktop ask.

use super::*;
use crate::machine_prepare::{self, Request};

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/machine/prepare", get(read).post(ask))
}

async fn read() -> Json<Value> {
    Json(json!(machine_prepare::shared().snapshot()))
}

async fn ask(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<Request>,
) -> Result<Json<Value>, HttpApiError> {
    let prepare = machine_prepare::shared();
    if let Some(identity) = &input.git {
        prepare.set_git(machine_prepare::copy_git_identity(identity).await);
    }
    let sessions = backend.sessions.clone();
    let snapshot = prepare.ask(&input.agents, input.audio, input.browser, move || {
        let sessions = sessions.clone();
        async move {
            dcc_tauri::commands::provider_commands::install_antigravity_for_state(&sessions)
                .await
                .map(|_| ())
        }
    });
    Ok(Json(json!(snapshot)))
}

#[cfg(test)]
mod tests {
    use crate::machine_prepare::{GitStep, Snapshot, Step};
    use serde_json::json;

    #[test]
    fn the_desktop_reads_each_step_by_its_state() {
        let mut snapshot = Snapshot::default();
        snapshot.agents.insert("codex".into(), Step::Installing);
        snapshot.agents.insert(
            "gemini".into(),
            Step::Failed {
                message: "sem rede".into(),
            },
        );
        snapshot.git = Some(GitStep::Copied {
            name: "W".into(),
            email: "w@example.com".into(),
        });
        assert_eq!(
            serde_json::to_value(&snapshot).unwrap(),
            json!({
                "agents": {
                    "codex": { "state": "installing" },
                    "gemini": { "state": "failed", "message": "sem rede" },
                },
                "git": { "state": "copied", "name": "W", "email": "w@example.com" },
                "audio": null,
                "browser": null,
            })
        );
    }
}
