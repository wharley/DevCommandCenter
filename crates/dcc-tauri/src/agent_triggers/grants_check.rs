//! "Conferir" under an agent's "Enviar sem perguntar": what the person set
//! that will not do what they expect, said before the first real case
//! shows it — a grant that holds in no project, a choice whose trigger is
//! off. Read
//! from what is stored, with no model; nothing here changes a grant.

use dcc_core::domain::agent_grants_check::{gaps, Grants};

pub use dcc_core::domain::agent_grants_check::Gap;

use super::{AgentTriggers, ReviewSend, Trigger};

impl AgentTriggers {
    /// What does not close in `agent_id`'s grants. The rules are the ones
    /// an agent reads the team's state with (`agent_grants_check`).
    pub fn auto_send_gaps(&self, agent_id: &str) -> Vec<Gap> {
        let Some(grants) = self.stored.auto_send.get(agent_id) else {
            return Vec::new();
        };
        let grants = Grants {
            paused: self.stored.paused,
            review: grants.review != ReviewSend::Ask,
            review_projects: grants.review_projects.clone(),
            deliver: grants.deliver,
            deliver_projects: grants.deliver_projects.clone(),
            fix_in_task: grants.fix_in_task,
            triggers: Trigger::ALL
                .into_iter()
                .filter(|trigger| self.is_on(agent_id, *trigger))
                .collect(),
        };
        gaps(&grants)
    }

    /// Whether the agent has anything granted, so the check has something
    /// to say.
    pub fn any_auto_send(&self, agent_id: &str) -> bool {
        self.stored.auto_send.get(agent_id).is_some_and(|grants| {
            grants.review != ReviewSend::Ask || grants.deliver || grants.fix_in_task
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn triggers() -> (tempfile::TempDir, AgentTriggers) {
        let dir = tempfile::tempdir().unwrap();
        let triggers = AgentTriggers::load(dir.path().join("agent-triggers.json"));
        (dir, triggers)
    }

    #[test]
    fn a_delivery_grant_holds_in_the_projects_picked() {
        let (_dir, mut triggers) = triggers();
        assert!(triggers.auto_send_gaps("dev").is_empty());
        assert!(!triggers.any_auto_send("dev"));
        triggers.set_deliver("dev", true);
        assert_eq!(triggers.auto_send_gaps("dev"), [Gap::HoldsNowhere]);
        triggers.set_deliver_in("dev", "app", true);
        // What to do when the pull request opens waits as a card: no gap.
        triggers.set_deliver_note("dev", "avise no #tech");
        assert!(triggers.auto_send_gaps("dev").is_empty());
        assert!(triggers.any_auto_send("dev"));
    }

    #[test]
    fn a_choice_needs_what_starts_it_and_a_pause_holds_all() {
        let (_dir, mut triggers) = triggers();
        triggers.set_fix_in_task("rev", true);
        assert_eq!(triggers.auto_send_gaps("rev"), [Gap::FixWithoutTrigger]);
        triggers.set("rev", Trigger::ReviewReceived, true);
        assert!(triggers.auto_send_gaps("rev").is_empty());
        // A review grant with no trigger never starts.
        triggers.set_review_send("rev", ReviewSend::Decide);
        assert_eq!(triggers.auto_send_gaps("rev"), [Gap::HoldsNowhere]);
        triggers.set_review_send_in("rev", "app", true);
        assert_eq!(triggers.auto_send_gaps("rev"), [Gap::ReviewNeverStarts]);
        triggers.set("rev", Trigger::ReviewRequested, true);
        assert!(triggers.auto_send_gaps("rev").is_empty());
        triggers.stored.paused = true;
        assert_eq!(triggers.auto_send_gaps("rev"), [Gap::Paused]);
    }
}
