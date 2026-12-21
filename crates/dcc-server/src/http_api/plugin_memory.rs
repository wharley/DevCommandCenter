//! The project's memory for the DCC plugin of Claude Code or Codex
//! (`plugin_mcp`, `plugin_hooks`): search it, keep a note in it, or keep a
//! turn of the host (its prompt and answer, as DCC keeps its own turns). This backend is the one
//! owner of the ai-memory sidecar; the plugin names the project
//! (`plugin_project`), so the memory is the same one DCC's own turns read
//! for that project.
use super::*;
use dcc_infra::ai_memory::{
    dedupe_hits, fit_assistant_message, fit_prompt, AiMemoryClient, AiMemoryConfig,
    AiMemoryHookEvent,
};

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
    /// The session whose prompt `query` is: only what is worth reading with
    /// it comes back. A search the agent makes has none.
    #[serde(default)]
    session_id: Option<String>,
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TurnInput {
    project_id: String,
    /// The host's session.
    session_id: String,
    /// The turn's own id: its prompt is kept once.
    turn: String,
    prompt: String,
    #[serde(default)]
    response: Option<String>,
    #[serde(default)]
    cwd: Option<String>,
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
        .query_ai_memory(config, query, limit, input.session_id.as_deref())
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
                "sessionId": hit.session_id,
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

pub(super) async fn turn(Json(input): Json<TurnInput>) -> Result<Json<Value>, HttpApiError> {
    let session_id = input.session_id.trim();
    let turn = input.turn.trim();
    if session_id.is_empty() || turn.is_empty() || input.prompt.trim().is_empty() {
        return Err(HttpApiError::bad_request(
            "sessionId, turn and prompt are required",
        ));
    }
    let config = config_for(&input.project_id)?;
    let client =
        AiMemoryClient::new(config).map_err(|error| HttpApiError::internal(error.to_string()))?;
    let batch = turn_batch(&input);
    let ack = client
        .ingest_batch(&batch)
        .await
        .map_err(|error| HttpApiError::service_unavailable(error.to_string()))?;
    Ok(Json(json!({
        "kept": ack.kept(),
        "dropped": ack.dropped_summary(),
    })))
}

/// A host's turn as DCC sends its own: the session's start, the prompt and
/// the answer, each with a key that makes sending it twice harmless.
fn turn_batch(input: &TurnInput) -> Vec<AiMemoryHookEvent> {
    let agent = input
        .agent
        .as_deref()
        .map(str::trim)
        .filter(|agent| !agent.is_empty())
        .unwrap_or("dcc-plugin")
        .to_string();
    let session_id = input.session_id.trim().to_string();
    let key = format!("dcc-plugin-{session_id}");
    let turn = input.turn.trim();
    let cwd = input.cwd.clone();
    let now = chrono::Utc::now().to_rfc3339();
    let event =
        |kind: &str, body: Value, ingest_key: String, source: Option<&str>| AiMemoryHookEvent {
            event: kind.into(),
            agent: agent.clone(),
            session_id: session_id.clone(),
            cwd: cwd.clone(),
            body,
            ingest_key,
            source_event: source.map(str::to_string),
        };
    let mut batch = vec![
        event(
            "session-start",
            json!({ "session_id": session_id, "cwd": cwd }),
            format!("{key}-start"),
            None,
        ),
        event(
            "user-prompt",
            json!({ "prompt": fit_prompt(input.prompt.trim()), "occurred_at": now }),
            format!("{key}-{turn}-prompt"),
            None,
        ),
    ];
    if let Some(response) = input
        .response
        .as_deref()
        .map(str::trim)
        .filter(|response| !response.is_empty())
    {
        use sha2::Digest;
        let digest = hex::encode(&sha2::Sha256::digest(response.as_bytes())[..8]);
        batch.push(event(
            "notification",
            json!({ "message": fit_assistant_message(response), "occurred_at": now }),
            format!("{key}-{turn}-reply-{digest}"),
            Some("dcc-assistant-message"),
        ));
    }
    batch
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
    fn a_turn_keeps_its_prompt_once_and_each_answer() {
        let input = |response: Option<&str>| TurnInput {
            project_id: "shop".into(),
            session_id: "abc".into(),
            turn: "t1".into(),
            prompt: "Add a discount".into(),
            response: response.map(str::to_string),
            cwd: Some("/p/shop".into()),
            agent: Some("claude-code".into()),
        };
        let first = turn_batch(&input(Some("Done.")));
        let kinds: Vec<_> = first.iter().map(|event| event.event.as_str()).collect();
        assert_eq!(kinds, ["session-start", "user-prompt", "notification"]);
        assert_eq!(first[1].ingest_key, "dcc-plugin-abc-t1-prompt");
        assert_eq!(first[1].body["prompt"], "Add a discount");
        assert_eq!(first[2].body["message"], "Done.");
        assert_eq!(first[2].agent, "claude-code");
        let again = turn_batch(&input(Some("Done, with tests.")));
        assert_eq!(again[1].ingest_key, first[1].ingest_key);
        assert_ne!(again[2].ingest_key, first[2].ingest_key);
        assert_eq!(turn_batch(&input(None)).len(), 2);
    }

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
