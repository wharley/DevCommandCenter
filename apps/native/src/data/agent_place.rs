//! Which computer an agent lives on, in its id: a machine's agent is kept in
//! memory as `<id>@<machine>`, as a machine's folder is marked with it
//! (`machines::machine_path`), because two computers have agents of the same
//! id (each one's Coordinator is `dcc-guide`) and one must never answer, show
//! or be stopped for the other. The mark is only this app's: what goes to a
//! computer says the agent by its own id there (`own`).

/// `agent` of `machine`, as this app names it.
pub fn on_machine(machine: &str, agent: &str) -> String {
    format!("{agent}@{machine}")
}

/// The machine an agent lives on; none for this computer's.
pub fn machine_of(agent: &str) -> Option<&str> {
    agent.rsplit_once('@').map(|(_, machine)| machine)
}

/// The agent's id on its own computer.
pub fn own(agent: &str) -> &str {
    agent.rsplit_once('@').map_or(agent, |(id, _)| id)
}

/// `id`, said by the computer `agent` lives on, as this app names it.
pub fn same_computer(agent: &str, id: &str) -> String {
    match machine_of(agent) {
        Some(machine) => on_machine(machine, id),
        None => id.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_id_on_two_computers_is_two_agents() {
        let there = on_machine("m-1", "dcc-guide");
        assert_ne!(there, "dcc-guide");
        assert_eq!(
            (machine_of(&there), own(&there)),
            (Some("m-1"), "dcc-guide")
        );
        assert_eq!(
            (machine_of("dcc-guide"), own("dcc-guide")),
            (None, "dcc-guide")
        );
    }
}
