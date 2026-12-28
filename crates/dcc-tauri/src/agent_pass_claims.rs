//! One pass per answer. DCC passes an answer's "@Teammate …" on its own a
//! few seconds after it ends (`agent_chain_runtime`), and the person may
//! pass it from the phone or the desktop: whoever claims the answer first
//! sends it, and the other does nothing. A pass that did not go gives the
//! answer back, so the person can still pass it.
//!
//! Kept in memory: after a restart, the passes already made are in the
//! conversations (`agent_chain::passed_answer`) and in `room-handoffs.json`.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassedBy {
    Dcc,
    Person,
}

fn claims() -> MutexGuard<'static, BTreeMap<String, PassedBy>> {
    static CLAIMS: OnceLock<Mutex<BTreeMap<String, PassedBy>>> = OnceLock::new();
    CLAIMS
        .get_or_init(|| Mutex::new(BTreeMap::new()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Takes the answer `key` for `by`; false when someone already has it.
pub fn claim(key: &str, by: PassedBy) -> bool {
    let mut claims = claims();
    if claims.contains_key(key) {
        return false;
    }
    claims.insert(key.to_string(), by);
    true
}

/// Gives the answer `key` back: its pass did not go.
pub fn release(key: &str) {
    claims().remove(key);
}

/// Who has the answer `key`.
pub fn claimed_by(key: &str) -> Option<PassedBy> {
    claims().get(key).copied()
}

/// The answers DCC has taken, for what shows them to notice a change.
pub fn taken_by_dcc() -> Vec<String> {
    claims()
        .iter()
        .filter(|(_, by)| **by == PassedBy::Dcc)
        .map(|(key, _)| key.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_to_claim_an_answer_passes_it_and_a_failed_pass_gives_it_back() {
        let key = "claims-test:t-1";
        assert!(claim(key, PassedBy::Dcc));
        assert!(!claim(key, PassedBy::Person));
        assert_eq!(claimed_by(key), Some(PassedBy::Dcc));
        assert!(taken_by_dcc().iter().any(|taken| taken == key));
        release(key);
        assert_eq!(claimed_by(key), None);
        assert!(claim(key, PassedBy::Person));
        assert!(!claim(key, PassedBy::Dcc));
        assert!(!taken_by_dcc().iter().any(|taken| taken == key));
    }
}
