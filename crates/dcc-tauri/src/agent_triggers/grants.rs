//! What an agent would do without asking, proposed to the person
//! (`Change::Grants`), written once they click "Aplicar" on its card: by the
//! app for the agents here, by the computer an agent lives on for its own
//! (`TriggerChange::Grant`). No agent ever does.

use dcc_core::domain::agent_change::Change;

use super::{AgentTriggers, ReviewSend};

/// Writes the grant as the card showed it: each place named is on or off
/// as its "after" says, then each switch. Places the person picked since
/// the proposal, which it does not name, stay.
pub fn apply_grants(change: &Change, triggers: &mut AgentTriggers) {
    let Change::Grants {
        agent_id,
        review,
        review_projects,
        deliver,
        deliver_projects,
        fix_in_task,
        triggers: switches,
    } = change
    else {
        return;
    };
    let each = |pair: &Option<(Vec<String>, Vec<String>)>| -> Vec<(String, bool)> {
        let Some((before, after)) = pair else {
            return Vec::new();
        };
        let mut all: Vec<String> = before.iter().chain(after).cloned().collect();
        all.sort();
        all.dedup();
        all.into_iter()
            .map(|id| {
                let on = after.contains(&id);
                (id, on)
            })
            .collect()
    };
    for (project, on) in each(review_projects) {
        triggers.set_review_send_in(agent_id, &project, on);
    }
    for (project, on) in each(deliver_projects) {
        triggers.set_deliver_in(agent_id, &project, on);
    }
    // What starts a grant comes before the grant.
    for switch in switches {
        triggers.set(agent_id, switch.trigger, switch.after);
    }
    if let Some((_, after)) = review {
        triggers.set_review_send(
            agent_id,
            match after.as_str() {
                "comment" => ReviewSend::Comment,
                "decide" => ReviewSend::Decide,
                _ => ReviewSend::Ask,
            },
        );
    }
    if let Some((_, after)) = deliver {
        triggers.set_deliver(agent_id, *after);
    }
    if let Some((_, after)) = fix_in_task {
        triggers.set_fix_in_task(agent_id, *after);
    }
}
