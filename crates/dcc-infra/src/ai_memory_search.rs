//! Finding what a project's memory holds. ai-memory searches its pages first
//! and answers with the conversations only when no page matched, so one page
//! that shares a word with the prompt hides every conversation. DCC keeps the
//! two apart: conversations in the project itself, which gets no pages, and
//! the team's decisions, which are pages, in a project beside it. A recall
//! asks both.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

use serde_json::{json, Value};

use crate::ai_memory::{dedupe_hits, AiMemoryClient, AiMemoryConfig, AiMemoryError, AiMemoryHit};
use crate::ai_memory_relevance::relevant_hits;

/// How many hits to ask for each one wanted: a conversation sent more than
/// once by DCC up to 0.3.27 is stored as many times, and the asking one is
/// there too.
const SPARE: usize = 8;

/// Pages ai-memory wrote by itself about the conversations, and the decisions
/// from before they had their own project.
const HIDING_PAGES: &[&str] = &["sessions/", "_lint/", "decisions/"];

impl AiMemoryConfig {
    /// Where the project's team decisions are.
    pub fn for_decisions(&self) -> Self {
        let mut config = self.clone();
        config.project = format!("{}::decisions", self.project);
        config
    }
}

impl AiMemoryClient {
    /// The decisions and conversations of the project that match `query`: at
    /// most `limit`, half of them decisions, then the conversations, the
    /// latest first. For a prompt sent in the session `asking`, only what is
    /// worth reading with it (`relevant_hits`).
    pub async fn recall(
        &self,
        query: &str,
        limit: usize,
        asking: Option<&str>,
    ) -> Result<Vec<AiMemoryHit>, AiMemoryError> {
        let decisions = Self::new(self.config().for_decisions())?;
        let (decided, talked) = tokio::join!(
            decisions.query_kind(query, limit, Some("decision")),
            self.query(query, limit * SPARE),
        );
        let worth = |hits| match asking {
            Some(session) => relevant_hits(query, session, hits),
            None => hits,
        };
        // Without the decisions, the conversations still help.
        Ok(together(
            worth(decided.unwrap_or_default()),
            worth(talked?),
            limit,
        ))
    }

    /// Deletes the pages that hide this project's conversations. They repeat
    /// what the conversations say, and ai-memory keeps their history in the
    /// Git repository of its wiki.
    pub async fn clear_hiding_pages(&self) -> Result<usize, AiMemoryError> {
        let mut gone = HashSet::new();
        loop {
            let recent = match self
                .call_tool("memory_recent", json!({ "limit": 100 }))
                .await
            {
                Ok(recent) => recent,
                // A project with nothing in the memory yet.
                Err(AiMemoryError::Response(error)) if error.contains("not found") => return Ok(0),
                Err(error) => return Err(error),
            };
            let mut paths = hiding_paths(&recent);
            // One that stays after it was deleted must not keep this going.
            paths.retain(|path| !gone.contains(path));
            if paths.is_empty() {
                return Ok(gone.len());
            }
            for path in paths {
                self.delete_page(&path).await?;
                gone.insert(path);
            }
        }
    }
}

/// `clear_hiding_pages` for a project, once per run of DCC. Only in the
/// ai-memory DCC itself runs: another server's pages are its owner's.
pub async fn clear_hiding_pages_once(config: AiMemoryConfig) {
    static DONE: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    if std::env::var_os("DCC_AI_MEMORY_DATA_DIR").is_none() {
        return;
    }
    let done = DONE.get_or_init(Default::default);
    let project = config.project.clone();
    if !done
        .lock()
        .is_ok_and(|mut done| done.insert(project.clone()))
    {
        return;
    }
    let cleared = match AiMemoryClient::new(config) {
        Ok(client) => client.clear_hiding_pages().await,
        Err(error) => Err(error),
    };
    match cleared {
        Ok(0) => {}
        Ok(deleted) => eprintln!("[DCC] {deleted} memory summaries left {project}"),
        Err(error) => {
            eprintln!("[DCC] memory summaries of {project} not removed: {error}");
            if let Ok(mut done) = done.lock() {
                done.remove(&project);
            }
        }
    }
}

fn together(
    mut decided: Vec<AiMemoryHit>,
    talked: Vec<AiMemoryHit>,
    limit: usize,
) -> Vec<AiMemoryHit> {
    decided.truncate(limit.div_ceil(2));
    let first = decided.len();
    decided.extend(talked);
    let mut hits = dedupe_hits(decided);
    hits.truncate(limit);
    // The best matches stay; among them, what was said last leads.
    let first = first.min(hits.len());
    hits[first..].sort_by(|a, b| b.created_at.cmp(&a.created_at));
    hits
}

/// The paths to delete in an answer of `memory_recent`.
fn hiding_paths(recent: &Value) -> Vec<String> {
    let text = recent["content"][0]["text"].as_str().unwrap_or_default();
    let pages: Value = serde_json::from_str(text).unwrap_or_default();
    pages["hits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|page| page["path"].as_str())
        .filter(|path| HIDING_PAGES.iter().any(|start| path.starts_with(start)))
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(title: &str) -> AiMemoryHit {
        AiMemoryHit {
            path: None,
            title: Some(title.into()),
            snippet: Some("text".into()),
            rank: None,
            created_at: None,
            session_id: None,
            kind: None,
        }
    }

    #[test]
    fn decisions_lead_and_leave_room_for_the_conversations() {
        let decided = ["d1", "d2", "d3"].map(hit).to_vec();
        let talked = ["a", "a", "b", "c"].map(hit).to_vec();
        let titles: Vec<_> = together(decided, talked, 4)
            .into_iter()
            .filter_map(|hit| hit.title)
            .collect();
        assert_eq!(titles, ["d1", "d2", "a", "b"]);
    }

    #[test]
    fn among_the_best_matches_the_latest_leads() {
        let at = |title: &str, at: &str| AiMemoryHit {
            created_at: Some(at.into()),
            ..hit(title)
        };
        let talked = vec![
            at("before", "2026-12-21T14:34:17Z"),
            at("after", "2026-12-21T14:35:02Z"),
            at("weak match", "2026-12-21T18:00:00Z"),
        ];
        let titles: Vec<_> = together(vec![hit("decision")], talked, 3)
            .into_iter()
            .filter_map(|hit| hit.title)
            .collect();
        assert_eq!(titles, ["decision", "after", "before"]);
    }

    #[test]
    fn only_the_pages_that_hide_conversations_leave() {
        let pages = json!({ "hits": [
            { "path": "sessions/a.md" },
            { "path": "_lint/report.md" },
            { "path": "decisions/cents.md" },
            { "path": "notes/mine.md" },
        ] });
        let recent = json!({ "content": [{ "type": "text", "text": pages.to_string() }] });
        assert_eq!(
            hiding_paths(&recent),
            ["sessions/a.md", "_lint/report.md", "decisions/cents.md"]
        );
    }
}
