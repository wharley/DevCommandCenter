//! The pages of a machine's tasks in the DCC Browser of the person's own
//! computer, with the logins they have there. The agent stays on the machine
//! and its `dcc_browser_*` tools are the same: where a page opens is decided
//! at each open, as Orca places its remote workspaces' pages.
//!
//! - DCC open on the paired computer: the page opens there; every operation
//!   goes to it and every report comes back, over the channel that computer
//!   already keeps open. Its cookies never leave it.
//! - No computer listening, a test, or a page that cannot open there: this
//!   machine's own browser (`machine_browser_host`), and the agent is told
//!   it lacks the person's logins (`place`).
//!
//! On the machine:
//! - `borrowed`: the computers listening and the pages they have.
//! - `placement`: offers each open to one, and opens it here otherwise.
//! - `stream`: the channel's subscription a computer listens on.
//! - `listening`: the ports a task's own servers listen on.
//! - `place`: what the agent hears of where its page is.
//!
//! On the person's computer (`http_api::browser_lender` listens):
//! - `permission`: whether a machine's task may use the Browser here, asked
//!   once per task, whatever access its agent has, and kept here only.
//! - `ports`: the task's servers on the same ports here.

pub mod borrowed;
pub mod listening;
pub mod permission;
pub mod place;
pub mod placement;
pub mod ports;
pub mod stream;
