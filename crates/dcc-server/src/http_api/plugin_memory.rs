//! The project's memory for the DCC plugin of Claude Code or Codex
//! (`plugin_mcp`): search it, or keep a note in it. This backend is the one
//! owner of the ai-memory sidecar; the plugin names the project
//! (`plugin_project`), so the memory is the same one DCC's own turns read
//! for that project.
use super::*;
use dcc_infra::ai_memory::{dedupe_hits, AiMemoryClient, AiMemoryConfig, AiMemoryHookEvent};

const DEFAULT_HITS: usize = 6;
const MAX_HITS: usize = 20;
const MAX_NOTE_CHARS: usize = 4_000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RecallInput {
    project_id: String,
    query: String,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RememberInput {
    project_id: String,
    note: String,
    #[serde(default)]
    cwd: Option<String>,
    /// The host the note came from (`claude-code`, `codex`).
    #[serde(default)]
    agent: Option<String>,
}

fn config_for(project_id: &str) -> Result<AiMemoryConfig, HttpApiError> {
    let project_id = project_id.trim();
    if project_id.is_empty() {
        return Err(HttpApiError::bad_request("projectId is required"));
    }
    AiMemoryConfig::from_env_for_project(project_id)
        .ok_or_else(|| HttpApiError::service_unavailable("DCC's memory (ai-memory) is not running"))
}

pub(super) async fn recall(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<RecallInput>,
) -> Result<Json<Value>, HttpApiError> {
    let query = input.query.trim();
    if query.is_empty() {
        return Err(HttpApiError::bad_request("query is required"));
    }
    let config = config_for(&input.project_id)?;
    let limit = input.limit.unwrap_or(DEFAULT_HITS).clamp(1, MAX_HITS);
    let hits = backend
        .sessions
        .query_ai_memory(config, query, limit)
        .await
        .map_err(|error| HttpApiError::service_unavailable(error.to_string()))?;
    let hits: Vec<Value> = dedupe_hits(hits)
        .into_iter()
        .map(|hit| {
            json!({
                "title": hit.title,
                "path": hit.path,
                "snippet": hit.snippet,
                "createdAt": hit.created_at,
                "kind": hit.kind,
            })
        })
        .collect();
    Ok(Json(json!({ "hits": hits })))
}

pub(super) async fn remember(
    Json(input): Json<RememberInput>,
) -> Result<Json<Value>, HttpApiError> {
    let note = input.note.trim();
    if note.is_empty() {
        return Err(HttpApiError::bad_request("note is required"));
    }
    if note.chars().count() > MAX_NOTE_CHARS {
        return Err(HttpApiError::bad_request(format!(
            "a note holds at most {MAX_NOTE_CHARS} characters"
        )));
    }
    let config = config_for(&input.project_id)?;
    let client =
        AiMemoryClient::new(config).map_err(|error| HttpApiError::internal(error.to_string()))?;
    let batch = note_batch(
        input.project_id.trim(),
        note,
        input.cwd.as_deref(),
        input.agent.as_deref(),
    );
    let ack = client
        .ingest_batch(&batch)
        .await
        .map_err(|error| HttpApiError::service_unavailable(error.to_string()))?;
    let kept = ack.kept();
    Ok(Json(json!({
        "kept": kept > 0,
        "dropped": ack.dropped_summary(),
    })))
}

/// One note as ai-memory takes a hook: the plugin's session for the project
/// (its start is the same event every time, so it is stored once), then the
/// note.
fn note_batch(
    project_id: &str,
    note: &str,
    cwd: Option<&str>,
    agent: Option<&str>,
) -> Vec<AiMemoryHookEvent> {
    let agent = agent
        .map(str::trim)
        .filter(|agent| !agent.is_empty())
        .unwrap_or("dcc-plugin")
        .to_string();
    let session_id = format!("dcc-plugin-{project_id}");
    let cwd = cwd.map(str::to_string);
    vec![
        AiMemoryHookEvent {
            event: "session-start".into(),
            agent: agent.clone(),
            session_id: session_id.clone(),
            cwd: cwd.clone(),
            body: json!({ "session_id": session_id, "cwd": cwd }),
            ingest_key: format!("{session_id}-start"),
            source_event: None,
        },
        AiMemoryHookEvent {
            event: "notification".into(),
            agent,
            session_id: session_id.clone(),
            cwd,
            body: json!({
                "message": note,
                "occurred_at": chrono::Utc::now().to_rfc3339(),
            }),
            ingest_key: format!("{session_id}-note-{}", uuid::Uuid::new_v4()),
            source_event: Some("dcc-plugin-note".into()),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_rides_on_the_plugins_session_for_the_project() {
        let batch = note_batch(
            "shop",
            "Prices are in cents.",
            Some("/p/shop"),
            Some("codex"),
        );
        assert_eq!(batch.len(), 2);
        assert_eq!(batch[0].event, "session-start");
        assert_eq!(batch[0].ingest_key, "dcc-plugin-shop-start");
        assert_eq!(batch[1].event, "notification");
        assert_eq!(batch[1].body["message"], "Prices are in cents.");
        assert_eq!(batch[1].agent, "codex");
        assert_eq!(batch[1].session_id, "dcc-plugin-shop");
        let again = note_batch("shop", "Other.", None, None);
        assert_ne!(again[1].ingest_key, batch[1].ingest_key);
        assert_eq!(again[1].agent, "dcc-plugin");
    }
}
