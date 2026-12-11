//! The order of the team's column, as the approved mockup has it: the
//! Coordinator on top, then the agents that need the person, then the rest
//! by how much is going on with them (working, a result ready, watching,
//! asleep), each group keeping the team's own order.

use crate::agent::Mood;

/// Where an agent goes in the column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Coordinator,
    NeedsYou,
    Team,
}

/// The column's rows, as indices into the team, each with its place.
pub(super) fn arrange(agents: &[(bool, Mood)]) -> Vec<(usize, Place)> {
    let rank = |mood: Mood| match mood {
        Mood::Working | Mood::Reading => 0,
        Mood::Done => 1,
        Mood::Watching => 2,
        Mood::Asleep => 3,
        Mood::NeedsYou => 4,
    };
    let place = |&(coordinator, mood): &(bool, Mood)| {
        if coordinator {
            Place::Coordinator
        } else if mood == Mood::NeedsYou {
            Place::NeedsYou
        } else {
            Place::Team
        }
    };
    let mut rows: Vec<(usize, Place, u8)> = agents
        .iter()
        .enumerate()
        .map(|(index, agent)| (index, place(agent), rank(agent.1)))
        .collect();
    let group = |place: Place| match place {
        Place::Coordinator => 0,
        Place::NeedsYou => 1,
        Place::Team => 2,
    };
    rows.sort_by_key(|&(index, place, rank)| (group(place), rank, index));
    rows.into_iter()
        .map(|(index, place, _)| (index, place))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_coordinator_leads_then_who_needs_you_then_the_busiest() {
        let team = [
            (false, Mood::Asleep),   // Revisor
            (false, Mood::Done),     // Backend
            (true, Mood::Working),   // Coordenador
            (false, Mood::NeedsYou), // QA
            (false, Mood::Working),  // Frontend
            (false, Mood::Watching), // Docs
        ];
        assert_eq!(
            arrange(&team),
            [
                (2, Place::Coordinator),
                (3, Place::NeedsYou),
                (4, Place::Team),
                (1, Place::Team),
                (5, Place::Team),
                (0, Place::Team),
            ]
        );
        // A Coordinator that needs the person stays on top.
        assert_eq!(arrange(&[(true, Mood::NeedsYou)])[0].1, Place::Coordinator);
    }
}
