//! Telling an agent something DCC did for it, in its own conversation,
//! unless something holds it (the pause, the quiet hours, its brake).

use std::sync::Arc;

use chrono::Utc;

use super::super::HttpBackend;

/// False when it is held now.
pub(super) fn may_hear(backend: &HttpBackend, agent_id: &str) -> bool {
    backend
        .agent_clock
        .get()
        .is_some_and(|clock| clock.held(agent_id, Utc::now()).is_ok())
}

pub(super) async fn tell(backend: &Arc<HttpBackend>, agent_id: &str, prompt: String) {
    let Some(clock) = backend.agent_clock.get() else {
        return;
    };
    if let Err(error) = clock.send_home(agent_id, prompt).await {
        eprintln!("[DCC][unattended] {agent_id} not told: {error}");
    }
}
