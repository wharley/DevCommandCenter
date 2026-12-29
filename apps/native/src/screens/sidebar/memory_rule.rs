//! When a machine's memory is worth a warning. The kernel's "elevated" is an
//! 8 GB Mac's ordinary day, so it warns only when it lasts, the Mac is
//! writing to swap and DCC holds a good part of the memory; "severe" warns
//! whoever caused it, once a second read agrees.

use std::collections::VecDeque;

use crate::data::machine_health::{Level, MachineHealth};

/// How long "elevated" lasts before it warns.
const LASTS_MS: i64 = 2 * 60_000;
/// How long a machine is fine before "até resolver" is over.
const RECOVERS_MS: i64 = 5 * 60_000;
/// Reads further apart than this say nothing about the time between them.
const GAP_MS: i64 = 100_000;
/// Written to swap over `LASTS_MS`, it is more than the odd page.
const SWAPPING: u64 = 256 * 1024 * 1024;

#[derive(Clone, Copy, Debug)]
struct Read {
    at: i64,
    level: Level,
    swapped_out: Option<u64>,
    dcc_weighs: bool,
}

/// One machine's last minutes.
#[derive(Clone, Debug, Default)]
pub(super) struct MemoryTrack {
    reads: VecDeque<Read>,
    warns: bool,
}

impl MemoryTrack {
    /// Takes a read; answers whether the machine warns.
    pub(super) fn take(&mut self, now: i64, health: &MachineHealth) -> bool {
        if self.reads.back().is_some_and(|last| now - last.at > GAP_MS) {
            self.reads.clear();
        }
        self.reads.push_back(Read {
            at: now,
            level: health.memory_level,
            swapped_out: health.swapped_out,
            dcc_weighs: health.dcc_weighs(),
        });
        // One read older than the longest wait stays, to measure it whole.
        while self
            .reads
            .get(1)
            .is_some_and(|read| now - read.at >= RECOVERS_MS)
        {
            self.reads.pop_front();
        }
        if self.last_two(|read| read.level == Level::Severe) || self.elevated_by_dcc() {
            self.warns = true;
        } else if self.last_two(|read| {
            read.level == Level::None || (read.level == Level::Elevated && !read.dcc_weighs)
        }) {
            self.warns = false;
        }
        self.warns
    }

    /// Fine for long enough to be over, not a dip.
    pub(super) fn recovered(&self) -> bool {
        self.since(RECOVERS_MS, |read| read.level == Level::None)
            .is_some()
    }

    fn last_two(&self, holds: impl Fn(&Read) -> bool) -> bool {
        self.reads.len() >= 2 && self.reads.iter().rev().take(2).all(holds)
    }

    /// The latest read at least `ms` old, when all from it on hold.
    fn since(&self, ms: i64, holds: impl Fn(&Read) -> bool) -> Option<&Read> {
        let now = self.reads.back()?.at;
        for read in self.reads.iter().rev() {
            if !holds(read) {
                return None;
            }
            if now - read.at >= ms {
                return Some(read);
            }
        }
        None
    }

    fn elevated_by_dcc(&self) -> bool {
        let Some(first) = self.since(LASTS_MS, |read| {
            read.level != Level::None && read.dcc_weighs
        }) else {
            return false;
        };
        let last = self.reads.back().and_then(|read| read.swapped_out);
        match (first.swapped_out, last) {
            (Some(before), Some(after)) => after.saturating_sub(before) >= SWAPPING,
            // Linux: its level already means waiting for memory.
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1024 * 1024 * 1024;

    fn read(level: Level, dcc_gb: u64, swapped_out: Option<u64>) -> MachineHealth {
        MachineHealth {
            memory_level: level,
            memory_total: 8 * GB,
            dcc_bytes: Some(dcc_gb * GB),
            swapped_out,
            ..Default::default()
        }
    }

    /// Every 30 s, `swap` more bytes each time; the last answer.
    fn run(
        track: &mut MemoryTrack,
        from: i64,
        reads: i64,
        level: Level,
        dcc: u64,
        swap: u64,
    ) -> bool {
        (0..reads).fold(false, |_, i| {
            track.take(
                (from + i) * 30_000,
                &read(level, dcc, Some((from + i) as u64 * swap)),
            )
        })
    }

    #[test]
    fn elevated_warns_only_when_it_lasts_swaps_and_dcc_weighs() {
        let warns = |reads, dcc, swap| {
            run(
                &mut MemoryTrack::default(),
                0,
                reads,
                Level::Elevated,
                dcc,
                swap,
            )
        };
        assert!(warns(5, 3, GB));
        assert!(!warns(4, 3, GB), "two minutes have not passed");
        assert!(!warns(20, 3, 0), "nothing goes to swap");
        assert!(!warns(20, 1, GB), "other programs hold it");
    }

    #[test]
    fn linux_warns_without_a_swap_count() {
        let mut track = MemoryTrack::default();
        let last = (0..5).fold(false, |_, i| {
            track.take(i * 30_000, &read(Level::Elevated, 3, None))
        });
        assert!(last);
    }

    #[test]
    fn severe_warns_on_the_second_read_whoever_holds_it() {
        let mut track = MemoryTrack::default();
        assert!(!run(&mut track, 0, 1, Level::Severe, 0, 0));
        assert!(run(&mut track, 1, 1, Level::Severe, 0, 0));
        // It goes once two reads are calm, not at the first dip.
        assert!(run(&mut track, 2, 1, Level::None, 0, 0));
        assert!(!run(&mut track, 3, 1, Level::None, 0, 0));
    }

    #[test]
    fn a_warning_goes_when_dcc_lets_the_memory_go() {
        let mut track = MemoryTrack::default();
        assert!(run(&mut track, 0, 5, Level::Elevated, 3, GB));
        assert!(!run(&mut track, 5, 2, Level::Elevated, 0, GB));
    }

    #[test]
    fn it_recovers_after_five_calm_minutes_read_in_a_row() {
        let mut track = MemoryTrack::default();
        run(&mut track, 0, 10, Level::None, 0, 0);
        assert!(!track.recovered());
        run(&mut track, 10, 1, Level::None, 0, 0);
        assert!(track.recovered());
        // The app was behind for a while: what passed is not known.
        run(&mut track, 100, 1, Level::None, 0, 0);
        assert!(!track.recovered());
    }
}
