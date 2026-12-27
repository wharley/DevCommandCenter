//! One pull request, one Reviewer: the repositories a machine's Reviewer
//! leaves to the computer paired with it, trigger by trigger. Only a machine
//! keeps this: it sees no other computer, while the paired one reads the
//! machine's triggers and gives way by itself. "Passar" writes it on the
//! machine first and only then turns the trigger on here, so at no moment
//! both review the same pull request.

use super::{AgentTriggers, Trigger};

fn key(agent_id: &str, trigger: Trigger) -> String {
    format!("{agent_id}|{}", trigger.id())
}

impl AgentTriggers {
    /// Whether the paired computer reviews `repository` (`owner/name`) for
    /// `trigger` instead of this agent.
    pub fn is_handed_over(&self, agent_id: &str, trigger: Trigger, repository: &str) -> bool {
        self.stored
            .handed_over
            .get(&key(agent_id, trigger))
            .is_some_and(|repositories| repositories.contains(&repository.to_lowercase()))
    }

    pub fn set_handed_over(
        &mut self,
        agent_id: &str,
        trigger: Trigger,
        repositories: &[String],
        over: bool,
    ) {
        let _lock = self.begin();
        let key = key(agent_id, trigger);
        let kept = self.stored.handed_over.entry(key.clone()).or_default();
        for repository in repositories {
            let repository = repository.to_lowercase();
            if over {
                kept.insert(repository);
            } else {
                kept.remove(&repository);
            }
        }
        if kept.is_empty() {
            self.stored.handed_over.remove(&key);
        }
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_triggers::TriggerChange;

    #[test]
    fn a_repository_handed_over_is_one_triggers_and_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agent-triggers.json");
        let mut triggers = AgentTriggers::load(path.clone());
        triggers.set("rev", Trigger::PrUpdated, true);
        let hand = |over| TriggerChange::HandOver {
            trigger: Trigger::PrUpdated,
            repositories: vec!["Acme/Checkout".into()],
            over,
        };
        triggers.apply("rev", hand(true));
        let read = AgentTriggers::load(path.clone());
        assert!(read.is_handed_over("rev", Trigger::PrUpdated, "acme/checkout"));
        // The trigger stays on for the rest, and the other trigger is its own.
        assert!(read.is_on("rev", Trigger::PrUpdated));
        assert!(!read.is_handed_over("rev", Trigger::PrUpdated, "acme/site"));
        assert!(!read.is_handed_over("rev", Trigger::ReviewRequested, "acme/checkout"));
        triggers.apply("rev", hand(false));
        assert!(!AgentTriggers::load(path).is_handed_over(
            "rev",
            Trigger::PrUpdated,
            "acme/checkout"
        ));
    }
}
