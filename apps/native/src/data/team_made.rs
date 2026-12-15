//! A team made from the folder suggestion's "Criar os N" (Synara #2674): the
//! card stays answered only while those agents exist. Delete one and the
//! same project gets the card again, with what is missing; "Agora não"
//! still closes it for good (`team_arrival::mark_project`). Kept in
//! `team-arrival.json`, where the page and the room each hold a copy: a
//! project's newest entry wins, and a team that left is kept as `gone` so
//! the other copy does not bring it back.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Right after "Criar os N" the team's list has not caught up yet.
const GRACE_SECONDS: i64 = 120;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MadeTeam {
    pub project_id: String,
    pub agent_ids: Vec<String>,
    pub at: DateTime<Utc>,
    #[serde(default)]
    pub gone: bool,
}

/// What became of a project's team.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MadeState {
    /// Every agent made is on the team (or the list has not caught up).
    Here,
    /// One of them left: the card may show again.
    Gone,
}

/// The state of `project`'s team made from the card, if it was made there.
pub fn made_state(
    made: &[MadeTeam],
    project: &str,
    agents: &[String],
    now: DateTime<Utc>,
) -> Option<MadeState> {
    let team = made
        .iter()
        .find(|team| team.project_id == project && !team.gone)?;
    let fresh = (now - team.at).num_seconds() < GRACE_SECONDS;
    let here = team.agent_ids.iter().all(|id| agents.contains(id));
    Some(if fresh || here {
        MadeState::Here
    } else {
        MadeState::Gone
    })
}

/// `entry` in `made`, replacing the project's older one.
pub fn put(made: &mut Vec<MadeTeam>, entry: MadeTeam) {
    match made
        .iter_mut()
        .find(|team| team.project_id == entry.project_id)
    {
        Some(team) if team.at <= entry.at => *team = entry,
        Some(_) => {}
        None => made.push(entry),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn team(at: DateTime<Utc>) -> MadeTeam {
        MadeTeam {
            project_id: "shop".into(),
            agent_ids: vec!["a-front".into(), "a-back".into()],
            at,
            gone: false,
        }
    }

    #[test]
    fn a_made_team_is_answered_only_while_its_agents_are_there() {
        let made_at = Utc::now() - chrono::Duration::minutes(10);
        let made = vec![team(made_at)];
        let both = ["a-front".to_string(), "a-back".to_string()];
        assert_eq!(
            made_state(&made, "shop", &both, Utc::now()),
            Some(MadeState::Here)
        );
        assert_eq!(
            made_state(&made, "shop", &both[..1], Utc::now()),
            Some(MadeState::Gone)
        );
        assert_eq!(made_state(&made, "site", &both, Utc::now()), None);
        // Just made: the list may not have them yet.
        let fresh = vec![team(Utc::now())];
        assert_eq!(
            made_state(&fresh, "shop", &[], Utc::now()),
            Some(MadeState::Here)
        );
    }

    #[test]
    fn the_newest_entry_of_a_project_wins() {
        let old = Utc::now() - chrono::Duration::minutes(10);
        let mut made = vec![team(old)];
        put(
            &mut made,
            MadeTeam {
                gone: true,
                ..team(Utc::now())
            },
        );
        assert!(made[0].gone);
        // An older copy does not bring it back.
        put(&mut made, team(old));
        assert!(made[0].gone);
        assert_eq!(made_state(&made, "shop", &[], Utc::now()), None);
    }
}
