//! Where to cut the audio heard so far, from the VAD's speech segments: a
//! phrase is done once a pause this long follows it (Orca's 0.6 s), and each
//! cut keeps a little audio ahead of the speech so a soft first syllable is
//! not clipped.

use crate::SAMPLE_RATE;

/// A pause this long ends the phrase before it.
pub const PAUSE_SECONDS: f32 = 0.6;
/// Audio kept ahead of detected speech.
pub const PREROLL_SECONDS: f32 = 0.4;
/// Audio kept after the speech ends.
pub const TAIL_SECONDS: f32 = 0.2;

fn samples(seconds: f32) -> usize {
    (seconds * SAMPLE_RATE as f32) as usize
}

/// Speech `[start, end)` in samples of the audio given to the VAD.
pub type Segment = (usize, usize);

/// The phrases already finished in `len` samples: the audio to decode and
/// how far the next pass starts. `None` while the speech is still going (or
/// there is none).
pub fn finished(segments: &[Segment], len: usize) -> Option<(std::ops::Range<usize>, usize)> {
    let pause = samples(PAUSE_SECONDS);
    let mut done = None;
    for (index, &(_, end)) in segments.iter().enumerate() {
        let next = segments.get(index + 1).map_or(len, |&(start, _)| start);
        if next.saturating_sub(end) >= pause {
            done = Some(index);
        }
    }
    let last = done?;
    let start = segments[0].0.saturating_sub(samples(PREROLL_SECONDS));
    let end = (segments[last].1 + samples(TAIL_SECONDS)).min(len);
    // The next pass starts just before the speech that follows, or at the end.
    let resume = segments.get(last + 1).map_or(end, |&(start, _)| {
        start.saturating_sub(samples(PREROLL_SECONDS)).max(end)
    });
    Some((start..end, resume))
}

/// The rest at the stop: from the first speech to the last, or nothing when
/// the VAD heard no speech at all.
pub fn remaining(segments: &[Segment], len: usize) -> Option<std::ops::Range<usize>> {
    let first = segments.first()?;
    let last = segments.last()?;
    Some(
        first.0.saturating_sub(samples(PREROLL_SECONDS))..(last.1 + samples(TAIL_SECONDS)).min(len),
    )
}

/// Joins phrase texts with one space, none doubled.
pub fn join(done: &str, next: &str) -> String {
    let next = next.trim();
    match (done.trim_end().is_empty(), next.is_empty()) {
        (true, _) => next.to_string(),
        (false, true) => done.trim_end().to_string(),
        (false, false) => format!("{} {next}", done.trim_end()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: usize = SAMPLE_RATE as usize;

    #[test]
    fn a_phrase_counts_once_a_long_enough_pause_follows_it() {
        // Speech from 1 s to 2 s, heard up to 2.3 s: still going.
        assert_eq!(finished(&[(S, 2 * S)], 2 * S + S * 3 / 10), None);
        // Heard up to 3 s: a 1 s pause, the phrase is done.
        let (range, resume) = finished(&[(S, 2 * S)], 3 * S).unwrap();
        assert_eq!(range, S - S * 4 / 10..2 * S + S * 2 / 10);
        assert_eq!(resume, range.end);
        // A short breath (0.2 s) inside a phrase does not cut it.
        assert_eq!(
            finished(&[(S, 2 * S), (2 * S + S / 5, 3 * S)], 3 * S + S / 10),
            None
        );
        // Two phrases with a real pause: the first is cut, the next starts
        // just before the second's speech.
        let (range, resume) = finished(&[(S, 2 * S), (4 * S, 5 * S)], 5 * S + S / 10).unwrap();
        assert_eq!(range.end, 2 * S + S / 5);
        assert_eq!(resume, 4 * S - S * 4 / 10);
    }

    #[test]
    fn silence_alone_has_nothing_to_decode() {
        assert_eq!(finished(&[], 10 * S), None);
        assert_eq!(remaining(&[], 10 * S), None);
        assert_eq!(remaining(&[(S, 2 * S)], 2 * S), Some(S - S * 4 / 10..2 * S));
        assert_eq!(
            join("Corrige o erro.", " E roda os testes. "),
            "Corrige o erro. E roda os testes."
        );
        assert_eq!(join("", "Oi"), "Oi");
        assert_eq!(join("Oi ", ""), "Oi");
    }
}
