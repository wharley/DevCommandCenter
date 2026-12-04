//! The conversations a person had in a project before DCC's plugin, put in
//! the project's memory once (`dcc_infra::past_sessions`), so the first
//! prompt there already finds what was decided. The plugin's `SessionStart`
//! asks for it every time; a mark per project (`plugin-imports/`) makes every
//! ask after the first one answer at once. It runs in the background: the
//! session does not wait for it.

use super::*;
use dcc_infra::ai_memory::{
    fit_assistant_message, fit_prompt, AiMemoryClient, AiMemoryHookEvent, MAX_BATCH_EVENTS,
};
use dcc_infra::past_sessions::{self, PastSession};

/// An import that said it was running this long ago did not finish.
const STALE_AFTER: chrono::Duration = chrono::Duration::hours(2);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ImportInput {
    project_id: String,
    /// The project's folder: sessions in it, or in a folder in it, count.
    checkout: String,
    /// The session asking, whose turns the hooks keep themselves.
    #[serde(default)]
    session_id: Option<String>,
}

pub(super) async fn import(Json(input): Json<ImportInput>) -> Result<Json<Value>, HttpApiError> {
    let project_id = input.project_id.trim().to_string();
    let checkout = PathBuf::from(input.checkout.trim());
    if project_id.is_empty() || !checkout.is_absolute() {
        return Err(HttpApiError::bad_request(
            "projectId and an absolute checkout are required",
        ));
    }
    let mark = mark_path(&project_id);
    if let Some(done) = read_mark(&mark).filter(|mark| !may_start(mark)) {
        return Ok(Json(json!({ "started": false, "import": done })));
    }
    let config = dcc_infra::ai_memory::AiMemoryConfig::from_env_for_project(&project_id)
        .ok_or_else(|| {
            HttpApiError::service_unavailable("DCC's memory (ai-memory) is not running")
        })?;
    let client =
        AiMemoryClient::new(config).map_err(|error| HttpApiError::internal(error.to_string()))?;
    write_mark(&mark, &json!({ "state": "running", "startedAt": now() }));
    let asking = input.session_id.unwrap_or_default();
    tokio::spawn(async move {
        let found = tokio::task::spawn_blocking(move || {
            let turns_dir = crate::plugin_turns::state_dir();
            let db = crate::plugin_project::default_db_path();
            past_sessions::in_folder(&checkout, Some(&db), &|session| {
                session == asking || crate::plugin_turns::knows(&turns_dir, session)
            })
        })
        .await
        .unwrap_or_default();
        let result = send(&client, &found).await;
        let sessions = found.len();
        let turns: usize = found.iter().map(|session| session.turns.len()).sum();
        write_mark(
            &mark,
            &match result {
                Ok(()) => json!({ "state": "done", "finishedAt": now(),
                    "sessions": sessions, "turns": turns }),
                Err(error) => json!({ "state": "failed", "finishedAt": now(), "error": error }),
            },
        );
        eprintln!(
            "[DCC] plugin memory import for {project_id}: {sessions} sessions, {turns} turns"
        );
    });
    Ok(Json(json!({ "started": true })))
}

async fn send(client: &AiMemoryClient, sessions: &[PastSession]) -> Result<(), String> {
    for session in sessions {
        for chunk in session_batch(session).chunks(MAX_BATCH_EVENTS) {
            client
                .ingest_batch(chunk)
                .await
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

/// A past session as the plugin keeps a turn (`plugin_memory::turn`), with
/// keys of its own: importing it again changes nothing.
fn session_batch(session: &PastSession) -> Vec<AiMemoryHookEvent> {
    let key = format!("dcc-import-{}", session.session_id);
    let cwd = Some(session.cwd.clone());
    let event =
        |kind: &str, body: Value, ingest_key: String, source: Option<&str>| AiMemoryHookEvent {
            event: kind.into(),
            agent: session.agent.into(),
            session_id: session.session_id.clone(),
            cwd: cwd.clone(),
            body,
            ingest_key,
            source_event: source.map(str::to_string),
        };
    let mut batch = vec![event(
        "session-start",
        json!({ "session_id": session.session_id, "cwd": session.cwd }),
        format!("{key}-start"),
        None,
    )];
    for (index, turn) in session.turns.iter().enumerate() {
        let at = turn.at.clone().unwrap_or_else(now);
        batch.push(event(
            "user-prompt",
            json!({ "prompt": fit_prompt(&turn.prompt), "occurred_at": at }),
            format!("{key}-{index}-prompt"),
            None,
        ));
        if let Some(response) = turn.response.as_deref().filter(|text| !text.is_empty()) {
            batch.push(event(
                "notification",
                json!({ "message": fit_assistant_message(response), "occurred_at": at }),
                format!("{key}-{index}-reply"),
                Some("dcc-assistant-message"),
            ));
        }
    }
    batch
}

fn mark_path(project_id: &str) -> PathBuf {
    let name: String = project_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(120)
        .collect();
    crate::daemon_client::default_app_data_dir()
        .join("plugin-imports")
        .join(format!("{name}.json"))
}

fn read_mark(path: &std::path::Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// A failed import is tried again, and so is one that never finished.
fn may_start(mark: &Value) -> bool {
    match mark["state"].as_str() {
        Some("done") => false,
        Some("running") => mark["startedAt"]
            .as_str()
            .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
            .is_none_or(|at| chrono::Utc::now() - at.with_timezone(&chrono::Utc) > STALE_AFTER),
        _ => true,
    }
}

fn write_mark(path: &std::path::Path, mark: &Value) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(error) = std::fs::write(path, mark.to_string()) {
        eprintln!(
            "[DCC] could not keep the import's mark {}: {error}",
            path.display()
        );
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_infra::past_sessions::PastTurn;

    #[test]
    fn a_past_session_is_kept_like_a_plugin_turn_with_its_own_keys() {
        let session = PastSession {
            agent: "codex",
            session_id: "r1".into(),
            cwd: "/p/shop".into(),
            modified: std::time::SystemTime::UNIX_EPOCH,
            turns: vec![
                PastTurn {
                    prompt: "Why does the build fail?".into(),
                    response: Some("A missing env var.".into()),
                    at: Some("2026-11-02T09:00:00Z".into()),
                },
                PastTurn {
                    prompt: "Fix it".into(),
                    response: None,
                    at: None,
                },
            ],
        };
        let batch = session_batch(&session);
        let keys: Vec<&str> = batch
            .iter()
            .map(|event| event.ingest_key.as_str())
            .collect();
        assert_eq!(
            keys,
            vec![
                "dcc-import-r1-start",
                "dcc-import-r1-0-prompt",
                "dcc-import-r1-0-reply",
                "dcc-import-r1-1-prompt"
            ]
        );
        assert!(batch.iter().all(|event| event.agent == "codex"));
        assert_eq!(batch[1].body["occurred_at"], "2026-11-02T09:00:00Z");
        assert_eq!(
            batch[2].source_event.as_deref(),
            Some("dcc-assistant-message")
        );
    }

    #[test]
    fn only_a_finished_import_is_not_started_again() {
        assert!(!may_start(&json!({ "state": "done" })));
        assert!(may_start(&json!({ "state": "failed" })));
        assert!(!may_start(
            &json!({ "state": "running", "startedAt": now() })
        ));
        let old = (chrono::Utc::now() - chrono::Duration::hours(3)).to_rfc3339();
        assert!(may_start(&json!({ "state": "running", "startedAt": old })));
    }
}
