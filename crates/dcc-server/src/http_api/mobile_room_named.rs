//! A message the paired desktop's Agentes page sends to one agent of this
//! machine (`agentId`): the person picked who, so no rule picks again. The
//! desktop is this machine's screen for its team (Synara's mates of another
//! computer); the turn runs here, on the agent's own provider and account.

use dcc_core::domain::team_room::RouteReason;
use serde_json::json;

use super::mobile_room_send::{destination_of, Destination};
use super::room_feed::Team;
use super::HttpApiError;

/// Where a message to `agent_id` goes: its conversation, started the first
/// time and queued behind a turn at work, as one from the rule would.
pub(super) fn named(team: &Team, agent_id: &str) -> Result<Destination, HttpApiError> {
    match team.agents.iter().find(|agent| agent.id == agent_id) {
        Some(agent) => {
            let session_id = team.conversation(&agent.id);
            Ok(destination_of(
                team,
                agent,
                RouteReason::Mention,
                session_id,
            ))
        }
        None => Err(HttpApiError::Refused(
            "roomNoAgent",
            "that agent is not on this computer".to_string(),
            json!({ "agentId": agent_id }),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_the_person_picked_gets_it_and_one_from_elsewhere_is_refused() {
        let team = super::super::room_feed::tests::team();
        let to = named(&team, "rev").ok().expect("rev is on this team");
        assert_eq!(to.agent.id, "rev");
        assert_eq!(to.reason, RouteReason::Mention);
        assert!(matches!(
            named(&team, "from-the-mac"),
            Err(HttpApiError::Refused("roomNoAgent", _, _))
        ));
    }
}
