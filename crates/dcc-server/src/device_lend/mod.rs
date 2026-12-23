//! The iOS Simulator lent to a paired machine. Apple's simulator only runs
//! on macOS, so a task on a Linux machine uses the one of the Mac paired
//! with it: the agent's `dcc_device_*` calls go to that Mac and its answers
//! come back, over the channel the Mac already keeps open.
//!
//! - `borrowed`, on the machine: hands each call to the Mac that is
//!   listening, and says at once when none is.
//! - `stream`, on the machine: the channel's subscription a Mac listens on.
//! - `permission`, on the Mac: whether this machine may use the simulator,
//!   asked once per machine and kept here, never on the machine.
//! - `project`, on the Mac: the task's own server (Expo's Metro) brought to
//!   the same port here, watched while its app is on a simulator.
//! - `expo_go`, on the Mac: the app Expo projects open in.

pub mod borrowed;
pub mod expo_go;
pub mod permission;
pub mod project;
pub mod stream;

/// A paired machine's name and whether it answers, for the simulator panel.
pub fn machine(id: &str) -> Option<(String, bool)> {
    use crate::http_api::machine_lists::{lists, Reach};
    lists()
        .reach_of(id)
        .map(|(name, reach)| (name, reach != Reach::Away))
}

/// The task of a machine's conversation, by its id and name.
pub fn task_of_session(session: &str) -> Option<(String, String)> {
    use crate::http_api::machine_lists::lists;
    let (machine, _) = lists().machine_of_session(session)?;
    let conversation = lists().conversation_on(&machine, session)?;
    Some((conversation.task, conversation.title))
}
