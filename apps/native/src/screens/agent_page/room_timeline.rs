//! The team room's order: its lines by time, compared as instants whatever
//! form each conversation writes them in, so a line at the same instant
//! keeps its place.

use crate::data::time::parse_ms;

/// The lines' indexes in time order.
pub(crate) fn order<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<usize> {
    let at = |value: &str| parse_ms(value).unwrap_or(i64::MAX);
    let mut slots: Vec<(i64, usize)> = lines
        .enumerate()
        .map(|(index, value)| (at(value), index))
        .collect();
    slots.sort_by_key(|(at, _)| *at);
    slots.into_iter().map(|(_, index)| index).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lines_sit_at_their_instant_whatever_their_form() {
        let lines = [
            "2026-11-09T11:16:43.098072+00:00",
            "2026-11-08T23:00:00.000000+00:00",
            "2026-11-09T10:05:00.000Z",
        ];
        assert_eq!(order(lines.iter().copied()), [1, 2, 0]);
    }
}
