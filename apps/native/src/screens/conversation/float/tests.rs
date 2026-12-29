//! What a floating conversation says of its last turn, and its times.

use super::facts::{Changes, Phase, changes, phase, span};
use crate::data::conversation::Conversation;
use crate::screens::conversation::tests::history;

#[test]
fn a_time_reads_in_words() {
    assert_eq!(span(47_900), "47 s");
    assert_eq!(span(130_000), "2 min 10 s");
    assert_eq!(span(4_020_000), "1 h 07 min");
    assert_eq!(span(-5), "0 s");
}

#[test]
fn the_phase_follows_the_last_turn() {
    // It waits on a permission, though its turn still runs.
    assert_eq!(phase(&history(true), Some(0), 9_000), Phase::Waiting);
    assert_eq!(phase(&history(false), None, 0), Phase::Stopped);
    let empty = Conversation::default();
    assert_eq!(phase(&empty, None, 0), Phase::Starting);
    let working = Conversation {
        running: true,
        ..Conversation::default()
    };
    assert_eq!(phase(&working, Some(1_000), 48_000), Phase::Working(47_000));
    // The sent prompt is there, the turn's start not yet.
    assert_eq!(phase(&working, None, 48_000), Phase::Starting);
}

#[test]
fn only_a_settled_turn_tells_what_it_changed() {
    let mut data = history(false);
    // Its last turn edited nothing.
    assert_eq!(changes(&data), None);
    let rows = std::sync::Arc::make_mut(&mut data.rows);
    let first = rows
        .iter()
        .position(|row| !row.annotations.is_empty())
        .unwrap();
    rows.truncate(first + 1);
    let expected = Changes {
        files: 1,
        additions: 1,
        deletions: 1,
    };
    assert_eq!(changes(&data), Some(expected));
    data.running = true;
    assert_eq!(changes(&data), None);
}
