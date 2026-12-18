//! Side questions ("À parte", `/btw`): read-only conversations about a
//! task's conversation, kept out of its history. The desktop opens and asks
//! them (`/api/v1/sessions/:id/side-questions`, `/api/v1/side-questions/…`);
//! the app reads them back where it reads the conversation: the database, or
//! the machine it runs on.
//! Blocking reads: call them off the UI thread.

use std::collections::HashMap;
use std::path::Path;

use dcc_core::domain::session::{AssistantMessagePhase, SessionEventRecord, SessionId};
use dcc_core::domain::team_room_live::{TurnNow, turn_now};
use dcc_core::domain::timeline::{Role, TimelineMessage, project_session};
use dcc_infra::db::SqliteSessionRepo;
use serde::Deserialize;
use serde_json::json;

use crate::data::conversation_source::Source;
use crate::data::desktop_api::{ApiError, DesktopApi, encode};

/// A tab's title: the first question's first line, this many characters.
const TITLE_CHARS: usize = 40;

/// One question and what came back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exchange {
    pub id: String,
    pub turn_id: Option<String>,
    pub question: String,
    /// The settled answer; empty while it is being written.
    pub answer: String,
}

/// One side question, as its tab shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideQuestion {
    pub session_id: String,
    pub title: String,
    /// When it was opened (RFC 3339): it read the conversation up to then.
    pub created_at: String,
    pub exchanges: Vec<Exchange>,
    /// Its last turn: answering, stopped or done.
    pub now: TurnNow,
}

impl SideQuestion {
    /// Answering, or about to: a question with nothing asked yet and no
    /// stop is the moment between its session and its first turn.
    pub fn answering(&self) -> bool {
        self.now.live().is_some() || (self.exchanges.is_empty() && !self.failed())
    }

    pub fn failed(&self) -> bool {
        self.now.stopped().is_some()
    }
}

/// Reads the side questions of one conversation from the computer it runs
/// on, keeping what it read: a question that said nothing new is not read
/// again (on a machine, one small request a beat).
pub struct Reader {
    source: Source,
    parent: String,
    kept: HashMap<String, Kept>,
}

struct Kept {
    events: Vec<SessionEventRecord>,
    question: SideQuestion,
}

/// A row of the machine's `GET …/side-questions`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    session_id: String,
    created_at: String,
    last_seq: u64,
}

impl Reader {
    pub fn new(db_path: &Path, parent: &str) -> Self {
        Self {
            source: Source::of_session(db_path, parent),
            parent: parent.to_string(),
            kept: HashMap::new(),
        }
    }

    fn rows(&self) -> anyhow::Result<Vec<Row>> {
        match &self.source {
            Source::Here(db_path) => {
                let sessions = SqliteSessionRepo::open_read_only(db_path)?;
                sessions
                    .list_side_questions(&self.parent)?
                    .into_iter()
                    .map(|row| {
                        let id = SessionId(row.session_id.clone());
                        Ok(Row {
                            last_seq: sessions.last_event_sequence_sync(&id)?,
                            session_id: row.session_id,
                            created_at: row.created_at,
                        })
                    })
                    .collect()
            }
            Source::Machine { ask, .. } => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct Answer {
                    side_questions: Vec<Row>,
                }
                let path = format!("/api/v1/sessions/{}/side-questions", encode(&self.parent));
                let answer: Answer = serde_json::from_value(ask(&path)?)?;
                Ok(answer.side_questions)
            }
        }
    }

    /// The conversation's side questions, oldest first.
    pub fn read(&mut self) -> anyhow::Result<Vec<SideQuestion>> {
        let rows = self.rows()?;
        self.kept
            .retain(|id, _| rows.iter().any(|row| row.session_id == *id));
        let mut list = Vec::with_capacity(rows.len());
        for row in rows {
            let mut events = match self.kept.remove(&row.session_id) {
                Some(kept) if end_of(&kept.events) == row.last_seq => {
                    list.push(kept.question.clone());
                    self.kept.insert(row.session_id, kept);
                    continue;
                }
                Some(kept) => kept.events,
                None => Vec::new(),
            };
            let fresh = self.source.events_after(&row.session_id, end_of(&events))?;
            if fresh.reset {
                events.clear();
            }
            events.extend(fresh.events);
            let messages = project_session(&events, &row.session_id);
            let question = side_question(row.session_id.clone(), row.created_at, &messages);
            list.push(question.clone());
            self.kept.insert(row.session_id, Kept { events, question });
        }
        Ok(list)
    }
}

fn end_of(events: &[SessionEventRecord]) -> u64 {
    events.last().map_or(0, |event| event.sequence)
}

fn side_question(
    session_id: String,
    created_at: String,
    messages: &[TimelineMessage],
) -> SideQuestion {
    let mut exchanges: Vec<Exchange> = Vec::new();
    for message in messages {
        match message.role {
            Role::User => exchanges.push(Exchange {
                id: message.id.clone(),
                turn_id: message.turn_id.clone(),
                question: message.content.trim().to_string(),
                answer: String::new(),
            }),
            Role::Assistant
                if message.assistant_phase != Some(AssistantMessagePhase::Commentary)
                    && !message.streaming =>
            {
                if let Some(last) = exchanges.last_mut()
                    && (message.turn_id.is_none() || message.turn_id == last.turn_id)
                {
                    if !last.answer.is_empty() {
                        last.answer.push_str("\n\n");
                    }
                    last.answer.push_str(message.content.trim());
                }
            }
            _ => {}
        }
    }
    let title = exchanges
        .first()
        .map(|first| title_of(&first.question))
        .unwrap_or_default();
    SideQuestion {
        session_id,
        title,
        created_at,
        exchanges,
        now: turn_now(messages),
    }
}

/// The question's first line, without a quote it carries, clipped.
pub fn title_of(question: &str) -> String {
    let line = question
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('>'))
        .unwrap_or_default();
    if line.chars().count() <= TITLE_CHARS {
        return line.to_string();
    }
    let clipped: String = line.chars().take(TITLE_CHARS - 1).collect();
    format!("{}…", clipped.trim_end())
}

/// The question as sent: the quoted passage (a reply, a selection) first,
/// as a blockquote, then what the person asked.
pub fn with_quote(question: &str, quote: Option<&str>) -> String {
    let question = question.trim();
    match quote.map(str::trim).filter(|quote| !quote.is_empty()) {
        Some(quote) => format!("{}\n\n{question}", blockquote(quote)),
        None => question.to_string(),
    }
}

pub fn blockquote(text: &str) -> String {
    text.lines()
        .map(|line| {
            if line.trim().is_empty() {
                ">".to_string()
            } else {
                format!("> {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

impl DesktopApi {
    /// Opens a side question about `parent` and sends its first turn.
    pub fn start_side_question(&self, parent: &str, prompt: &str) -> Result<String, ApiError> {
        let value = self.post(
            &format!("/api/v1/sessions/{}/side-questions", encode(parent)),
            &json!({ "prompt": prompt }),
        )?;
        Ok(value
            .get("sessionId")
            .and_then(|id| id.as_str())
            .unwrap_or_default()
            .to_string())
    }

    /// Asks an open side question something more.
    pub fn ask_side_question(&self, side: &str, prompt: &str) -> Result<(), ApiError> {
        self.post(
            &format!("/api/v1/side-questions/{}/turns", encode(side)),
            &json!({ "prompt": prompt }),
        )
        .map(|_| ())
    }

    /// Closes a side question; its history goes with it.
    pub fn close_side_question(&self, side: &str) -> Result<(), ApiError> {
        self.post(
            &format!("/api/v1/side-questions/{}/close", encode(side)),
            &json!({}),
        )
        .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_skips_the_quote_and_clips() {
        assert_eq!(title_of("> trecho\n\nPor que no fim?"), "Por que no fim?");
        let long = "a".repeat(60);
        let title = title_of(&long);
        assert_eq!(title.chars().count(), TITLE_CHARS);
        assert!(title.ends_with('…'));
    }

    #[test]
    fn the_quote_goes_first_as_a_blockquote() {
        assert_eq!(
            with_quote(" por quê? ", Some("linha um\n\nlinha dois")),
            "> linha um\n>\n> linha dois\n\npor quê?"
        );
        assert_eq!(with_quote("por quê?", Some("  ")), "por quê?");
    }

    #[test]
    fn a_machines_questions_are_read_again_only_when_they_said_more() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
        let (end, reads) = (Arc::new(AtomicU64::new(1)), Arc::new(AtomicUsize::new(0)));
        let (end_there, reads_there) = (end.clone(), reads.clone());
        let ask = move |path: &str| -> anyhow::Result<serde_json::Value> {
            let end = end_there.load(Ordering::SeqCst);
            if path == "/api/v1/sessions/parent/side-questions" {
                return Ok(json!({ "sideQuestions": [
                    { "sessionId": "side", "createdAt": "2026-12-18T10:00:00Z", "lastSeq": end }
                ] }));
            }
            reads_there.fetch_add(1, Ordering::SeqCst);
            let after: u64 = path
                .split("after=")
                .nth(1)
                .and_then(|rest| rest.split('&').next())
                .unwrap()
                .parse()
                .unwrap();
            let events: Vec<_> = (after + 1..=end)
                .map(|sequence| {
                    json!({
                        "eventId": format!("e-{sequence}"), "sessionId": "side",
                        "sequence": sequence, "occurredAt": "2026-12-18T10:00:00Z",
                        "kind": { "type": "queued_turn_removed", "queuedTurnId": "q" },
                    })
                })
                .collect();
            Ok(json!({ "events": events, "lastSeq": end, "hasMore": false }))
        };
        let mut reader = Reader {
            source: Source::Machine {
                machine: "m-1".into(),
                ask: Box::new(ask),
            },
            parent: "parent".into(),
            kept: HashMap::new(),
        };
        assert_eq!(reader.read().unwrap().len(), 1);
        reader.read().unwrap();
        assert_eq!(reads.load(Ordering::SeqCst), 1, "nothing new, nothing read");
        end.store(3, Ordering::SeqCst);
        reader.read().unwrap();
        assert_eq!(reads.load(Ordering::SeqCst), 2);
        assert_eq!(end_of(&reader.kept["side"].events), 3);
    }

    #[test]
    fn a_question_not_yet_started_counts_as_answering() {
        let mut question = SideQuestion {
            session_id: "s".into(),
            title: String::new(),
            created_at: String::new(),
            exchanges: Vec::new(),
            now: TurnNow::Idle,
        };
        assert!(question.answering());
        question.exchanges.push(Exchange {
            id: "e".into(),
            turn_id: Some("t".into()),
            question: "por quê?".into(),
            answer: "porque sim".into(),
        });
        assert!(!question.answering());
    }
}
