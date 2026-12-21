//! Sending conversations to ai-memory from the durable outbox: the periodic
//! drain, which takes every turn that ended, and the export one session needs
//! now (a task completed or about to be deleted, a retry the person asked
//! for). Each send carries what came after the last one (`memory_mark`).
//!
//! The outbox is shared by every session and ordered by due time, so asking
//! for "the next due export" is not asking for this session's export: an
//! older entry (a long conversation that keeps timing out) would be exported
//! instead and the deletion would find its own session still pending.

use super::*;

impl SessionCommandState {
    /// Queues the conversations with a new ended turn and runs what is due,
    /// without holding any provider/session transition lock. A failed attempt
    /// is delayed with bounded exponential backoff.
    pub async fn drain_ai_memory_outbox(&self, limit: usize) -> Result<usize> {
        if AiMemoryConfig::from_env_for_project("").is_none() {
            return Ok(0);
        }
        for project in self.session_repo.projects_with_conversations()? {
            if let Some(config) = AiMemoryConfig::from_env_for_project(&project) {
                clear_hiding_pages_once(config).await;
            }
        }
        self.session_repo.queue_unsaved_conversations(limit)?;
        let now = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
        let entries = self.session_repo.list_due_ai_memory_exports(&now, limit)?;
        let mut completed = 0;
        for entry in entries {
            if self
                .export_outbox_entry(entry, project_memory_config)
                .await?
            {
                completed += 1;
            }
        }
        Ok(completed)
    }

    /// Queues this session's export and runs it now, whatever else is waiting
    /// in the outbox. A failure stays queued with its backoff, as in a drain.
    pub async fn export_ai_memory_session_now(&self, session_id: &SessionId) -> Result<()> {
        self.export_ai_memory_session_with(session_id, project_memory_config)
            .await
    }

    async fn export_ai_memory_session_with(
        &self,
        session_id: &SessionId,
        config_for: impl FnOnce(&Session) -> Option<AiMemoryConfig>,
    ) -> Result<()> {
        self.session_repo.enqueue_ai_memory_export(session_id)?;
        let Some(entry) = self.session_repo.get_ai_memory_export(session_id)? else {
            return Ok(());
        };
        self.export_outbox_entry(entry, config_for)
            .await
            .map(|_| ())
    }

    /// One outbox entry: `true` when the export completed and left the outbox.
    async fn export_outbox_entry(
        &self,
        entry: AiMemoryOutboxEntry,
        config_for: impl FnOnce(&Session) -> Option<AiMemoryConfig>,
    ) -> Result<bool> {
        let Some(session) = self.peek_session(&entry.session_id).await? else {
            self.session_repo
                .complete_ai_memory_export(&entry.session_id)?;
            return Ok(false);
        };
        let events =
            SessionEventRepo::list_events_by_session(&self.session_repo, &entry.session_id).await?;
        let event_count = events.len();
        let after = self.session_repo.memory_mark(&entry.session_id)?;
        let started_at = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
        let Some(config) = config_for(&session) else {
            // Keep the request durable when memory is disabled for this
            // run; enabling it again will resume the pending export.
            return Ok(false);
        };
        let endpoint = config.base_url.clone();
        if !self.allow_ai_memory_export(&endpoint) {
            eprintln!(
                "[DCC] ai-memory export circuit is open for {}; keeping session {} pending",
                endpoint, entry.session_id.0
            );
            return Ok(false);
        }
        match Self::send_to_ai_memory(&session, &events, after, config).await {
            Ok(ack) if ack.failed_index.is_none() => {
                self.record_ai_memory_export_success(&endpoint);
                let finished_at = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
                // A drop is terminal: retrying would be refused the same
                // way, so the export completes but says what was lost.
                let dropped_note = ack.dropped_summary().map(|summary| {
                    format!(
                        "ai-memory discarded {} of {} events ({summary})",
                        ack.dropped().len(),
                        ack.accepted
                    )
                });
                self.record_ai_memory_export_history(
                    &entry.session_id,
                    "completed",
                    entry.attempts.saturating_add(1),
                    event_count,
                    ack.kept(),
                    None,
                    dropped_note.as_deref(),
                    &started_at,
                    &finished_at,
                )?;
                if let Some(last) = events.last() {
                    self.session_repo
                        .set_memory_mark(&entry.session_id, last.sequence)?;
                }
                self.session_repo
                    .complete_ai_memory_export(&entry.session_id)?;
                Ok(true)
            }
            Ok(ack) => {
                self.record_ai_memory_export_success(&endpoint);
                let error = format!(
                    "ai-memory acknowledged a partial batch; failed event index {}",
                    ack.failed_index.unwrap_or_default()
                );
                self.schedule_ai_memory_retry(
                    &entry,
                    event_count,
                    ack.kept(),
                    &error,
                    &started_at,
                )?;
                eprintln!(
                    "[DCC] ai-memory export retry scheduled for session {}: {error}",
                    entry.session_id.0
                );
                Ok(false)
            }
            Err(error) => {
                let opened = self.record_ai_memory_export_failure(&endpoint);
                let bounded_error = error.to_string().chars().take(500).collect::<String>();
                self.schedule_ai_memory_retry(&entry, event_count, 0, &bounded_error, &started_at)?;
                let circuit_note = if opened {
                    " (circuit opened for 30s)"
                } else {
                    ""
                };
                eprintln!(
                    "[DCC] ai-memory export retry scheduled for session {}{}: {bounded_error}",
                    entry.session_id.0, circuit_note
                );
                Ok(false)
            }
        }
    }

    /// Sends what the session said after the event `after`.
    async fn send_to_ai_memory(
        session: &Session,
        events: &[SessionEventRecord],
        after: u64,
        config: AiMemoryConfig,
    ) -> Result<AiMemoryBatchAck> {
        let batch = build_hook_batch(session, events, after);
        let client = AiMemoryClient::new(config)
            .map_err(|error| dcc_core::CoreError::Repository(error.to_string()))?;
        let mut ack = AiMemoryBatchAck::default();
        let mut accepted_indices = Vec::new();
        let mut results = Vec::new();
        for (chunk_index, chunk) in batch.chunks(MAX_BATCH_EVENTS).enumerate() {
            let chunk_ack = client
                .ingest_batch(chunk)
                .await
                .map_err(|error| dcc_core::CoreError::Repository(error.to_string()))?;
            ack.accepted += chunk_ack.accepted;
            if let Some(indices) = chunk_ack.accepted_indices {
                accepted_indices.extend(
                    indices
                        .into_iter()
                        .map(|index| chunk_index * MAX_BATCH_EVENTS + index),
                );
            }
            if let Some(chunk_results) = chunk_ack.results {
                results.extend(chunk_results.into_iter().map(|mut result| {
                    result.index += chunk_index * MAX_BATCH_EVENTS;
                    result
                }));
            }
            if ack.failed_index.is_none() {
                ack.failed_index = chunk_ack
                    .failed_index
                    .map(|index| chunk_index * MAX_BATCH_EVENTS + index);
            }
            ack.processed =
                Some(ack.processed.unwrap_or(0) + chunk_ack.processed.unwrap_or(chunk.len()));
        }
        ack.accepted_indices = (!accepted_indices.is_empty()).then_some(accepted_indices);
        ack.results = (!results.is_empty()).then_some(results);
        Ok(ack)
    }

    fn schedule_ai_memory_retry(
        &self,
        entry: &AiMemoryOutboxEntry,
        event_count: usize,
        accepted_count: usize,
        error: &str,
        started_at: &str,
    ) -> Result<()> {
        let delay_seconds = (5_i64 << entry.attempts.min(9)).min(900);
        let next_attempt = (Utc::now() + ChronoDuration::seconds(delay_seconds))
            .to_rfc3339_opts(SecondsFormat::Millis, true);
        let finished_at = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
        self.record_ai_memory_export_history(
            &entry.session_id,
            "retrying",
            entry.attempts.saturating_add(1),
            event_count,
            accepted_count,
            Some(&next_attempt),
            Some(error),
            started_at,
            &finished_at,
        )?;
        self.session_repo
            .fail_ai_memory_export(&entry.session_id, &next_attempt, error)
    }
}

fn project_memory_config(session: &Session) -> Option<AiMemoryConfig> {
    AiMemoryConfig::from_env_for_project(&session.project_id.0)
}

/// Why a deletion cannot go ahead yet: the session and, when an attempt
/// failed, what ai-memory answered.
pub(crate) fn export_pending_error(
    session_id: &SessionId,
    entry: &AiMemoryOutboxEntry,
) -> dcc_core::CoreError {
    let reason = entry
        .last_error
        .as_deref()
        .map(|error| format!(": {error}"))
        .unwrap_or_default();
    dcc_core::CoreError::Repository(format!(
        "ai-memory export is still pending for session {}{reason}",
        session_id.0
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::session::SessionState;

    fn session(id: &str) -> Session {
        Session {
            id: SessionId(id.to_string()),
            project_id: ProjectId(format!("project-{id}")),
            workspace_id: WorkspaceId(format!("workspace-{id}")),
            additional_workspace_ids: Vec::new(),
            provider_id: "codex".to_string(),
            model: None,
            provider_runtime: None,
            working_directory_override: None,
            state: SessionState::Completed,
            created_at: "2026-01-01T00:00:00Z".to_string(),
            updated_at: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    /// No events means an empty batch, which never reaches the network.
    fn unreachable_memory(_: &Session) -> Option<AiMemoryConfig> {
        Some(AiMemoryConfig::new(
            "http://127.0.0.1:9".to_string(),
            "dcc-workspace".to_string(),
            "dcc-project".to_string(),
        ))
    }

    #[tokio::test(flavor = "current_thread")]
    async fn exporting_a_session_skips_older_exports_waiting_in_the_outbox() {
        let root = tempfile::tempdir().expect("state root");
        let root = std::fs::canonicalize(root.path()).expect("physical state root");
        let state =
            SessionCommandState::new_headless(root.join("state.sqlite"), root.join("app-data"));
        let older = session("long-conversation");
        let deleting = session("task-being-deleted");
        for session in [&older, &deleting] {
            SessionRepo::save_session(&state, session)
                .await
                .expect("save session");
        }
        // A long conversation whose export keeps failing waits at the head of
        // the outbox, as it did when the task deletion was refused.
        state
            .session_repo
            .enqueue_ai_memory_export(&older.id)
            .expect("queue older export");
        state
            .session_repo
            .fail_ai_memory_export(&older.id, "2026-01-01T00:00:00.000Z", "timed out")
            .expect("older export failed");
        state
            .session_repo
            .enqueue_ai_memory_export(&deleting.id)
            .expect("queue deleting export");
        let now = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
        let head = state
            .session_repo
            .list_due_ai_memory_exports(&now, 1)
            .expect("due exports");
        assert_eq!(
            head[0].session_id, older.id,
            "a one-entry drain takes the older one"
        );

        state
            .export_ai_memory_session_with(&deleting.id, unreachable_memory)
            .await
            .expect("export the deleting session");

        assert!(state
            .ai_memory_export_status(&deleting.id)
            .expect("status")
            .is_none());
        assert!(state
            .ai_memory_export_status(&older.id)
            .expect("status")
            .is_some());
    }

    /// An ai-memory that takes every batch, and the bodies it got.
    async fn taking_memory() -> (String, Arc<Mutex<Vec<String>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("listen");
        let url = format!("http://{}", listener.local_addr().expect("address"));
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let got = bodies.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut raw = Vec::new();
                let body = loop {
                    let mut part = [0u8; 4096];
                    let read = stream.read(&mut part).await.expect("read");
                    raw.extend_from_slice(&part[..read]);
                    let text = String::from_utf8_lossy(&raw).to_string();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else {
                        continue;
                    };
                    let length: usize = head
                        .lines()
                        .find_map(|line| {
                            line.to_lowercase()
                                .strip_prefix("content-length: ")?
                                .parse()
                                .ok()
                        })
                        .expect("a length");
                    if body.len() >= length {
                        break body.to_string();
                    }
                };
                got.lock().expect("bodies").push(body);
                let answer = r#"{"accepted":1}"#;
                let _ = stream
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                            answer.len()
                        )
                        .as_bytes(),
                    )
                    .await;
            }
        });
        (url, bodies)
    }

    #[tokio::test(flavor = "current_thread")]
    async fn each_send_carries_only_what_was_said_since_the_last() {
        let root = tempfile::tempdir().expect("state root");
        let root = std::fs::canonicalize(root.path()).expect("physical state root");
        let state =
            SessionCommandState::new_headless(root.join("state.sqlite"), root.join("app-data"));
        let talk = session("open-task");
        SessionRepo::save_session(&state, &talk)
            .await
            .expect("save");
        let say = |sequence: u64, prompt: &str| SessionEventRecord {
            event_id: format!("e{sequence}"),
            session_id: talk.id.clone(),
            sequence,
            occurred_at: "2026-12-21T10:00:00Z".into(),
            kind: SessionEventKind::TurnStarted {
                turn_id: dcc_core::domain::session::TurnId(format!("t{sequence}")),
                prompt: prompt.into(),
                plan_mode: None,
                model: None,
                evidence: None,
                retry_of_turn_id: None,
                approval_policy: None,
            },
        };
        let (url, bodies) = taking_memory().await;
        let memory = |_: &Session| Some(AiMemoryConfig::new(url.clone(), "w", "p"));
        for (sequence, prompt) in [(1, "Calcular o frete"), (2, "Agora o prazo")] {
            SessionEventRepo::append_event(&state.session_repo, &say(sequence, prompt))
                .await
                .expect("event");
            state
                .export_ai_memory_session_with(&talk.id, memory)
                .await
                .expect("export");
        }
        let bodies = bodies.lock().expect("bodies");
        assert_eq!(bodies.len(), 2);
        assert!(bodies[0].contains("Calcular o frete"));
        assert!(bodies[1].contains("Agora o prazo") && !bodies[1].contains("Calcular o frete"));
    }

    #[test]
    fn a_pending_export_says_what_ai_memory_answered() {
        let session_id = SessionId("pending".to_string());
        let failed = AiMemoryOutboxEntry {
            session_id: session_id.clone(),
            attempts: 2,
            next_attempt_at: "2026-01-01T00:00:00.000Z".to_string(),
            last_error: Some("request timed out".to_string()),
        };
        assert_eq!(
            export_pending_error(&session_id, &failed).to_string(),
            "repository error: ai-memory export is still pending for session pending: request timed out"
        );
        let never_tried = AiMemoryOutboxEntry {
            last_error: None,
            ..failed
        };
        assert!(export_pending_error(&session_id, &never_tried)
            .to_string()
            .ends_with("for session pending"));
    }
}
