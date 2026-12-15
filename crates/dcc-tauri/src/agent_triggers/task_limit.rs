//! How many tasks the agents keep running at once (Synara's parallel
//! tasks, 8 by default, 1–12): past it a task waits "Na fila" and starts
//! when one of the running ends (`agent_task_queue`). Kept with the
//! triggers in `agent-triggers.json`, and only once the person picks a
//! number: the default is never written, so a later default still reaches
//! whoever never changed it (Synara wrote it back on load and kept people
//! on an old one).

use super::AgentTriggers;

pub const DEFAULT_TASK_LIMIT: usize = 8;
pub const MIN_TASK_LIMIT: usize = 1;
pub const MAX_TASK_LIMIT: usize = 12;

impl AgentTriggers {
    /// The tasks agents may run at once.
    pub fn task_limit(&self) -> usize {
        self.stored
            .task_limit
            .map_or(DEFAULT_TASK_LIMIT, |limit| limit.clamp(MIN_TASK_LIMIT, MAX_TASK_LIMIT))
    }

    /// The person's choice; the default clears it.
    pub fn set_task_limit(&mut self, limit: usize) {
        let _lock = self.begin();
        let limit = limit.clamp(MIN_TASK_LIMIT, MAX_TASK_LIMIT);
        let stored = (limit != DEFAULT_TASK_LIMIT).then_some(limit);
        if self.stored.task_limit != stored {
            self.stored.task_limit = stored;
            self.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_is_kept_only_once_the_person_picks_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agent-triggers.json");
        let mut triggers = AgentTriggers::load(path.clone());
        assert_eq!(triggers.task_limit(), DEFAULT_TASK_LIMIT);
        // Reading never writes the default.
        assert!(!path.exists());
        triggers.set_task_limit(3);
        assert_eq!(AgentTriggers::load(path.clone()).task_limit(), 3);
        triggers.set_task_limit(40);
        assert_eq!(AgentTriggers::load(path.clone()).task_limit(), MAX_TASK_LIMIT);
        triggers.set_task_limit(DEFAULT_TASK_LIMIT);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("taskLimit"), "{text}");
    }
}
