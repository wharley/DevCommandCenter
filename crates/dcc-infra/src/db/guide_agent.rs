//! The Coordinator (`dcc_core::domain::agent_guide`) is on every team: the
//! app makes it when it starts, makes it again after a deletion, and turns
//! the Guide it replaces into it once (its name and its face, when the
//! person never renamed it). Not when the database opens: every reader
//! beside the app opens it too, and a read should write nothing. The
//! Reviewer is made there with it, once: deleted, it stays deleted.

use super::*;
use dcc_core::domain::agent::ReviewerPresetText;
use dcc_core::domain::agent_guide::{GUIDE_NAME, GUIDE_PRESET, OLD_GUIDE_NAME, guide_draft};

/// Its row's id: the same everywhere, so two processes opening the database
/// at once make one Coordinator.
const GUIDE_ID: &str = "dcc-guide";
/// The Reviewer's first name, in the Coordinator's language.
const REVIEWER_NAME: &str = "Revisor";

/// Makes the Coordinator when no row of it exists, brings a deleted one
/// back, and renames the Guide it replaces.
fn seed_guide(conn: &rusqlite::Connection) -> Result<()> {
    let repository = |error: rusqlite::Error| dcc_core::CoreError::Repository(error.to_string());
    let draft = guide_draft()
        .normalized()
        .map_err(dcc_core::CoreError::InvalidInput)?;
    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
    let seeded: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM dcc_agents WHERE preset = ?1 AND visiting = 0)",
            params![GUIDE_PRESET],
            |row| row.get(0),
        )
        .map_err(repository)?;
    if seeded {
        conn.execute(
            "UPDATE dcc_agents SET deleted_at = NULL, updated_at = ?2 WHERE preset = ?1 AND deleted_at IS NOT NULL",
            params![GUIDE_PRESET, now],
        )
        .map_err(repository)?;
        // The Guide still as DCC named it becomes the Coordinator whole:
        // its name and the ink octopus. One the person renamed keeps theirs.
        conn.execute(
            "UPDATE dcc_agents SET name = ?2, avatar_color = ?4, avatar_shape = ?5, avatar_accessory = ?6, avatar_eyes = ?7, updated_at = ?8 WHERE preset = ?1 AND name = ?3",
            params![
                GUIDE_PRESET,
                GUIDE_NAME,
                OLD_GUIDE_NAME,
                draft.avatar.color,
                draft.avatar.shape,
                draft.avatar.accessory,
                draft.avatar.eyes,
                now,
            ],
        )
        .map_err(repository)?;
        return Ok(());
    }
    let access = serde_json::to_string(&draft.tool_access)
        .map_err(|error| dcc_core::CoreError::Repository(error.to_string()))?;
    conn.execute(
        "INSERT OR IGNORE INTO dcc_agents (id, name, role, kickoff_prompt, provider_id, model, avatar_color, avatar_arms, avatar_eyes, preset, created_at, updated_at, offer_prompt, avatar_shape, avatar_accessory, tool_access_json) VALUES (?1, ?2, ?3, '', NULL, NULL, ?4, ?5, ?6, ?7, ?8, ?8, '', ?9, ?10, ?11)",
        params![
            GUIDE_ID,
            draft.name,
            draft.role,
            draft.avatar.color,
            draft.avatar.arms,
            draft.avatar.eyes,
            GUIDE_PRESET,
            now,
            draft.avatar.shape,
            draft.avatar.accessory,
            access,
        ],
    )
    .map_err(repository)?;
    Ok(())
}

impl SqliteSessionRepo {
    /// This computer's DCC starting, with or without a screen: the
    /// Coordinator is on its team, and its own Reviewer the first time.
    pub fn ensure_house_team(&self) -> Result<()> {
        self.ensure_guide()?;
        self.list_resident_agents(&ReviewerPresetText {
            name: REVIEWER_NAME.to_string(),
            ..ReviewerPresetText::default()
        })
        .map(|_| ())
    }

    fn ensure_guide(&self) -> Result<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|error| dcc_core::CoreError::Repository(error.to_string()))?;
        seed_guide(&conn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::agent_guide::GUIDE_ROLE;

    #[test]
    fn the_coordinator_is_always_on_the_team() {
        let repo = SqliteSessionRepo::from_connection(Arc::new(Mutex::new(
            Connection::open_in_memory().unwrap(),
        )))
        .unwrap();
        let text = ReviewerPresetText::default();
        // Opening the database makes nobody.
        assert!(repo.list_stored_resident_agents(&text).unwrap().is_empty());
        repo.ensure_guide().unwrap();
        repo.ensure_guide().unwrap();
        let agents = repo.list_resident_agents(&text).unwrap();
        let presets: Vec<_> = agents.iter().map(|agent| agent.preset.as_deref()).collect();
        // The house's agents first: the Coordinator, then the Reviewer.
        assert_eq!(presets, [Some("guide"), Some("reviewer")]);
        let coordinator = agents[0].clone();
        assert_eq!(
            (coordinator.id.as_str(), coordinator.name.as_str()),
            (GUIDE_ID, "Coordenador")
        );
        assert_eq!(coordinator.role, GUIDE_ROLE);
        assert_eq!(
            (
                coordinator.avatar.shape.as_str(),
                coordinator.avatar.color.as_str()
            ),
            ("octopus", "ink")
        );
        // Renamed by the person, its role stays DCC's and the name theirs.
        let mut draft = dcc_core::domain::agent_guide::guide_draft();
        draft.name = "Tuca".to_string();
        draft.role = "anything".to_string();
        repo.save_resident_agent(Some(&coordinator.id), draft)
            .unwrap();
        repo.ensure_guide().unwrap();
        let saved = repo.load_resident_agent(&coordinator.id).unwrap().unwrap();
        assert_eq!(saved.name, "Tuca");
        // Deleted, it comes back.
        assert!(repo.delete_resident_agent(&coordinator.id).unwrap());
        repo.ensure_guide().unwrap();
        assert!(repo.load_resident_agent(&coordinator.id).unwrap().is_some());
    }

    #[test]
    fn a_new_computer_gets_its_own_coordinator_and_reviewer_once() {
        let repo = SqliteSessionRepo::from_connection(Arc::new(Mutex::new(
            Connection::open_in_memory().unwrap(),
        )))
        .unwrap();
        let team = || {
            repo.list_stored_resident_agents(&ReviewerPresetText::default())
                .unwrap()
        };
        repo.ensure_house_team().unwrap();
        repo.ensure_house_team().unwrap();
        let made = team();
        let names: Vec<_> = made.iter().map(|agent| agent.name.as_str()).collect();
        assert_eq!(names, ["Coordenador", "Revisor"]);
        // The person deleted the Reviewer: it does not come back.
        repo.delete_resident_agent(&made[1].id).unwrap();
        repo.ensure_house_team().unwrap();
        assert_eq!(team().len(), 1);
    }

    #[test]
    fn the_guide_becomes_the_coordinator_once() {
        let repo = SqliteSessionRepo::from_connection(Arc::new(Mutex::new(
            Connection::open_in_memory().unwrap(),
        )))
        .unwrap();
        repo.ensure_guide().unwrap();
        {
            let conn = repo.conn.lock().unwrap();
            conn.execute(
                "UPDATE dcc_agents SET name = 'Guia', avatar_color = 'cyan', avatar_shape = 'cloud', avatar_accessory = 'none' WHERE id = ?1",
                params![GUIDE_ID],
            )
            .unwrap();
        }
        repo.ensure_guide().unwrap();
        let agent = repo.load_resident_agent(GUIDE_ID).unwrap().unwrap();
        assert_eq!(agent.name, "Coordenador");
        assert_eq!(
            (agent.avatar.shape.as_str(), agent.avatar.color.as_str()),
            ("octopus", "ink")
        );
    }
}
