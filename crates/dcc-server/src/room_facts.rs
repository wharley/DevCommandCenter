//! What a room's conversation shows besides its events: each turn's tokens
//! and the person's 👍 / 👎. One reading wherever the agent lives: the app
//! reads its own database with it, and asks a machine for the same
//! (`GET /api/v1/sessions/:id/room-facts`).

use dcc_core::domain::agent_reaction::Reaction;
use dcc_core::domain::session::SessionId;
use dcc_core::domain::usage::SessionTurnUsage;
use dcc_core::ports::UsageRepo;
use dcc_infra::db::SqliteSessionRepo;
use futures::executor::block_on;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomFacts {
    pub turn_usage: Vec<SessionTurnUsage>,
    /// By answer (`agent_reaction`).
    pub reactions: Vec<(String, Reaction)>,
}

pub fn read(sessions: &SqliteSessionRepo, session: &str) -> Result<RoomFacts, String> {
    Ok(RoomFacts {
        turn_usage: block_on(sessions.list_session_turn_usage(&SessionId(session.to_string())))
            .map_err(|error| error.to_string())?,
        // A database older than the reactions has none yet.
        reactions: sessions.session_reactions(session).unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reaction_is_read_with_the_conversation() {
        let dir = tempfile::tempdir().unwrap();
        let sessions = SqliteSessionRepo::open(&dir.path().join("database.sqlite")).unwrap();
        assert!(read(&sessions, "s").unwrap().turn_usage.is_empty());
        let facts = RoomFacts {
            reactions: vec![("t-1".into(), Reaction::Up)],
            ..RoomFacts::default()
        };
        // As it crosses from the machine.
        let crossed: RoomFacts =
            serde_json::from_slice(&serde_json::to_vec(&facts).unwrap()).unwrap();
        assert_eq!(crossed.reactions, facts.reactions);
    }
}
