//! The status poll redraws the column only when the checkout moved, plus a
//! slow beat for the clock: the column is a cached view, so its "há 2 min"
//! stamps (the Git history) only move when it redraws.

use std::time::{Duration, Instant};

/// Relative stamps read in minutes: half of one keeps them close.
const STAMP_BEAT: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(super) struct StatusBeat(Option<Instant>);

impl StatusBeat {
    /// The column redrew for a new status.
    pub(super) fn drawn(&mut self, now: Instant) {
        self.0 = Some(now);
    }

    /// The same status again: redraw only once the stamps may have moved.
    pub(super) fn stamps_due(&mut self, now: Instant) -> bool {
        let due = self
            .0
            .is_none_or(|at| now.saturating_duration_since(at) >= STAMP_BEAT);
        if due {
            self.0 = Some(now);
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_status_redraws_only_every_stamp_beat() {
        let start = Instant::now();
        let mut beat = StatusBeat::default();
        assert!(beat.stamps_due(start));
        assert!(!beat.stamps_due(start + Duration::from_secs(10)));
        assert!(!beat.stamps_due(start + Duration::from_secs(29)));
        assert!(beat.stamps_due(start + STAMP_BEAT));
        beat.drawn(start + Duration::from_secs(40));
        assert!(!beat.stamps_due(start + Duration::from_secs(60)));
        assert!(beat.stamps_due(start + Duration::from_secs(70)));
    }
}
