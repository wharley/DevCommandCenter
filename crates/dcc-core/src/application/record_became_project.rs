//! Records that a conversation without a project became one, where it
//! happened in the conversation.

use uuid::Uuid;

use crate::{
    domain::session::{SessionEventKind, SessionEventRecord, SessionId},
    ports::{AppendEventOutcome, CoreEvent, EventBus, SessionEventRepo},
    Result,
};

pub async fn record_became_project<E, B>(
    session_events: &E,
    events: &B,
    session_id: &SessionId,
    name: &str,
) -> Result<()>
where
    E: SessionEventRepo + Sync,
    B: EventBus + Sync,
{
    let history = session_events.list_events_by_session(session_id).await?;
    let record = SessionEventRecord {
        event_id: Uuid::new_v4().to_string(),
        session_id: session_id.clone(),
        sequence: history.last().map(|event| event.sequence + 1).unwrap_or(1),
        occurred_at: chrono::Utc::now().to_rfc3339(),
        kind: SessionEventKind::ConversationBecameProject {
            name: name.to_string(),
        },
    };
    if let AppendEventOutcome::Inserted(event) = session_events.append_event(&record).await? {
        events
            .publish_durable_session(
                &event,
                CoreEvent::SessionConversationBecameProject {
                    session_id: session_id.0.clone(),
                    name: name.to_string(),
                },
            )
            .await?;
    }
    Ok(())
}
