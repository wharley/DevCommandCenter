//! The microphone's frames (any rate, any channel count) to the 16 kHz mono
//! the models take: channels averaged, then a box low-pass over each output
//! step (no aliasing from 44.1/48 kHz), which is plenty for speech.

/// Averages interleaved channels into one.
pub fn to_mono(frames: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return frames.to_vec();
    }
    frames
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect()
}

/// Resamples mono audio from `from` Hz to `to` Hz.
pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    let step = from as f64 / to as f64;
    let len = (input.len() as f64 / step).floor() as usize;
    let mut out = Vec::with_capacity(len);
    for index in 0..len {
        let start = index as f64 * step;
        if step > 1.0 {
            // Downsampling: the mean of the input samples this output covers.
            let first = start.floor() as usize;
            let last = ((start + step).ceil() as usize).min(input.len());
            let window = &input[first..last.max(first + 1).min(input.len())];
            out.push(window.iter().sum::<f32>() / window.len() as f32);
        } else {
            // Upsampling: linear between the two neighbours.
            let left = start.floor() as usize;
            let right = (left + 1).min(input.len() - 1);
            let fraction = (start - left as f64) as f32;
            out.push(input[left] * (1.0 - fraction) + input[right] * fraction);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forty_eight_khz_stereo_becomes_sixteen_khz_mono() {
        let stereo: Vec<f32> = (0..9600).flat_map(|_| [0.5, -0.5]).collect();
        let mono = to_mono(&stereo, 2);
        assert_eq!(mono.len(), 9600);
        assert!(mono.iter().all(|sample| sample.abs() < 1e-6));
        let tone: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.01).sin()).collect();
        let out = resample(&tone, 48_000, 16_000);
        assert_eq!(out.len(), 16_000);
        let odd = resample(&tone[..44_100], 44_100, 16_000);
        assert_eq!(odd.len(), 16_000);
        assert!(odd
            .iter()
            .all(|sample| sample.is_finite() && sample.abs() <= 1.0));
    }
}
