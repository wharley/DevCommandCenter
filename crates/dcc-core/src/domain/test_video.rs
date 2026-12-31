//! What of a test's page goes into its video, the same on the Mac and on a
//! machine: only the frames that show something new, with the waits cut
//! short, so minutes of an agent thinking are not watched.

/// The longest wait between two frames of the video, in seconds.
const MAX_GAP: f64 = 1.2;
/// How long the last frame stays.
pub const LAST_SHOWS: f64 = 1.5;
/// Past this the video only gets its last frame: GitHub takes 10 MB.
const MAX_SECONDS: f64 = 240.0;
/// Every how many pixels two frames are compared.
const SAMPLE: usize = 4;
/// Sampled pixels that may differ in "the same" frame: a caret blinks.
const SAME: usize = 6;

/// The page as it is now, RGBA.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub stride: usize,
    pub pixels: Vec<u8>,
}

impl Frame {
    /// Whether the numbers hold together.
    pub fn is_whole(&self) -> bool {
        self.width > 0
            && self.height > 0
            && self.stride >= self.width * 4
            && self.pixels.len() >= self.stride * self.height
    }

    pub fn same_as(&self, other: &Self) -> bool {
        if (self.width, self.height) != (other.width, other.height) {
            return false;
        }
        let mut changed = 0;
        for y in (0..self.height).step_by(SAMPLE) {
            for x in (0..self.width).step_by(SAMPLE) {
                let (one, two) = (y * self.stride + x * 4, y * other.stride + x * 4);
                if self.pixels[one..one + 3] != other.pixels[two..two + 3] {
                    changed += 1;
                    if changed > SAME {
                        return false;
                    }
                }
            }
        }
        true
    }
}

/// Where each frame goes in the video.
#[derive(Debug, Default)]
pub struct Cut {
    /// The last frame written: when it came and where it is.
    last: Option<(f64, f64)>,
}

impl Cut {
    /// A frame that shows something new came `now`; none past the end.
    pub fn place(&mut self, now: f64) -> Option<f64> {
        let at = match self.last {
            None => 0.0,
            Some((came, at)) => at + (now - came).clamp(0.02, MAX_GAP),
        };
        if at > MAX_SECONDS {
            return None;
        }
        self.last = Some((now, at));
        Some(at)
    }

    /// Where the video ends.
    pub fn end(&self) -> f64 {
        self.last.map_or(0.0, |(_, at)| at + LAST_SHOWS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(shade: u8, mark: usize) -> Frame {
        let (width, height) = (401, 300);
        let mut pixels = vec![shade; width * 4 * height];
        for y in 0..mark {
            for x in 0..mark {
                pixels[(y * width + x) * 4] = 255 - shade;
            }
        }
        Frame {
            width,
            height,
            stride: width * 4,
            pixels,
        }
    }

    #[test]
    fn a_blinking_caret_is_not_news_and_a_new_line_is() {
        let still = page(250, 0);
        assert!(still.same_as(&page(250, 4)), "a caret");
        assert!(!still.same_as(&page(250, 20)), "a word");
        assert!(!still.same_as(&page(10, 0)));
    }

    #[test]
    fn waits_are_cut_and_the_end_stays_for_a_moment() {
        let mut cut = Cut::default();
        assert_eq!(cut.place(3.0), Some(0.0));
        assert_eq!(cut.place(3.5), Some(0.5));
        assert_eq!(cut.place(63.5), Some(0.5 + MAX_GAP));
        assert_eq!(cut.end(), 0.5 + MAX_GAP + LAST_SHOWS);
        let mut long = Cut {
            last: Some((0.0, MAX_SECONDS)),
        };
        assert_eq!(long.place(1.0), None);
        assert_eq!(long.end(), MAX_SECONDS + LAST_SHOWS);
    }
}
