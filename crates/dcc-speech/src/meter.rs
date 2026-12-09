//! The waveform's level, 0–1, from the microphone's RMS (after Orca's
//! dictation meter): a slowly following noise floor is taken off, the rest is
//! scaled against the loudest recent speech (a quiet headset still moves the
//! bars), and the result rises fast and falls slowly.

#[derive(Debug, Clone)]
pub struct Meter {
    noise_floor: f32,
    /// The loudest recent speech above the floor; decays so the scale
    /// follows the microphone and the voice.
    loudest: f32,
    level: f32,
}

impl Default for Meter {
    fn default() -> Self {
        Self {
            noise_floor: 0.004,
            loudest: MIN_SCALE,
            level: 0.0,
        }
    }
}

/// Speech at least this far above the floor fills the bars.
const MAX_SCALE: f32 = 0.16;
/// A quiet microphone still needs this much above the floor to reach the top.
const MIN_SCALE: f32 = 0.01;

impl Meter {
    /// One chunk's RMS in; the new level out.
    pub fn push(&mut self, rms: f32) -> f32 {
        self.noise_floor =
            (self.noise_floor * 0.96 + rms.min(self.noise_floor * 2.0) * 0.04).max(0.0005);
        let above = (rms - self.noise_floor).max(0.0);
        self.loudest = (self.loudest * 0.995)
            .max(above)
            .clamp(MIN_SCALE, MAX_SCALE);
        let raw = (above / self.loudest).clamp(0.0, 1.0);
        let smoothing = if raw > self.level { 0.58 } else { 0.2 };
        self.level += (raw - self.level) * smoothing;
        self.level
    }
}

#[cfg(test)]
mod tests {
    use super::Meter;

    #[test]
    fn silence_stays_low_and_a_quiet_voice_still_moves() {
        let mut meter = Meter::default();
        for _ in 0..200 {
            meter.push(0.002);
        }
        assert!(meter.push(0.002) < 0.05);
        // A headset that peaks around 0.01 RMS still reaches most of the bar.
        let mut top: f32 = 0.0;
        for _ in 0..10 {
            top = top.max(meter.push(0.012));
        }
        assert!(top > 0.6, "{top}");
        // And falls back once the voice stops.
        for _ in 0..30 {
            meter.push(0.002);
        }
        assert!(meter.push(0.002) < 0.1);
    }
}
