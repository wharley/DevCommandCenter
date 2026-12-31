//! The video of a test, written while it runs: the page's frames go to a
//! thread of its own, which keeps the ones that show something new and
//! leaves the waits out, so minutes of an agent thinking are not watched.
//! It lands beside the test's pictures (`video.mp4`, and its last frame as
//! `video.png`) only when the test ends with a result.

#[cfg(target_os = "macos")]
mod encode;

use std::path::{Path, PathBuf};
use std::sync::mpsc;

/// The widest video; a phone's page keeps its own width.
pub const MAX_WIDTH: u32 = 1280;
/// The longest wait between two frames of the video, in seconds.
const MAX_GAP: f64 = 1.2;
/// How long the last frame stays.
const LAST_SHOWS: f64 = 1.5;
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
    fn is_whole(&self) -> bool {
        self.width > 0
            && self.height > 0
            && self.stride >= self.width * 4
            && self.pixels.len() >= self.stride * self.height
    }

    fn same_as(&self, other: &Self) -> bool {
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

    fn save_png(&self, path: &Path) -> Option<()> {
        let rows: Vec<u8> = (0..self.height)
            .flat_map(|y| &self.pixels[y * self.stride..y * self.stride + self.width * 4])
            .copied()
            .collect();
        image::RgbaImage::from_raw(self.width as u32, self.height as u32, rows)?
            .save(path)
            .ok()
    }
}

/// Where each frame goes in the video.
#[derive(Debug, Default)]
struct Cut {
    /// The last frame written: when it came and where it is.
    last: Option<(f64, f64)>,
}

impl Cut {
    /// A frame that shows something new came `now`; none past the end.
    fn place(&mut self, now: f64) -> Option<f64> {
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
    fn end(&self) -> f64 {
        self.last.map_or(0.0, |(_, at)| at + LAST_SHOWS)
    }
}

enum Message {
    Frame(Frame, f64),
    /// Keep it; the answer is how many seconds it has.
    Finish(futures::channel::oneshot::Sender<Result<u32, String>>),
}

/// A video being written. Dropped before `finish`, it leaves nothing.
pub struct TestVideoWriter {
    messages: mpsc::SyncSender<Message>,
    started: std::time::Instant,
}

/// Where the videos of tests are written, `None` for an id DCC did not make.
fn folder(shots: &Path, test: &str) -> Option<PathBuf> {
    super::test_runs::is_ours(test).then(|| shots.join(test))
}

impl TestVideoWriter {
    pub fn start(shots: &Path, test: &str) -> Result<Self, String> {
        let folder = folder(shots, test).ok_or("this test has no folder")?;
        std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        // Frames the thread has no time for are left out, not piled up.
        let (messages, inbox) = mpsc::sync_channel(4);
        std::thread::Builder::new()
            .name("test-video".into())
            .spawn(move || write(&folder, &inbox))
            .map_err(|error| error.to_string())?;
        Ok(Self {
            messages,
            started: std::time::Instant::now(),
        })
    }

    pub fn frame(&self, frame: Frame) {
        let now = self.started.elapsed().as_secs_f64();
        let _ = self.messages.try_send(Message::Frame(frame, now));
    }

    /// Off the UI thread: the queue may be full for a moment.
    pub fn finish(self) -> futures::channel::oneshot::Receiver<Result<u32, String>> {
        let (reply, answer) = futures::channel::oneshot::channel();
        let _ = self.messages.send(Message::Finish(reply));
        answer
    }
}

fn write(folder: &Path, inbox: &mpsc::Receiver<Message>) {
    let part = folder.join("video.part.mp4");
    let _ = std::fs::remove_file(&part);
    let mut file: Option<Encoder> = None;
    let mut cut = Cut::default();
    let mut written: Option<Frame> = None;
    let mut latest: Option<Frame> = None;
    let mut failed: Option<String> = None;
    for message in inbox {
        match message {
            Message::Frame(frame, now) => {
                if failed.is_some() || !frame.is_whole() {
                    continue;
                }
                if written.as_ref().is_some_and(|last| last.same_as(&frame)) {
                    latest = Some(frame);
                    continue;
                }
                if let Some(at) = cut.place(now) {
                    let done = match file.as_mut() {
                        Some(file) => file.add(&frame, at),
                        None => Encoder::new(&part, &frame).and_then(|mut new| {
                            new.add(&frame, at)?;
                            file = Some(new);
                            Ok(())
                        }),
                    };
                    match done {
                        Ok(()) => written = Some(frame.clone()),
                        Err(error) => failed = Some(error),
                    }
                }
                latest = Some(frame);
            }
            Message::Finish(reply) => {
                let result = match (failed.take(), file.take(), latest.take()) {
                    (Some(error), ..) => Err(error),
                    (None, Some(file), Some(last)) => {
                        // Past the longest video, how it ended still shows.
                        let news = written.as_ref().is_none_or(|shown| !shown.same_as(&last));
                        keep(folder, &part, file, &last, news, cut.end())
                    }
                    _ => Err("the page gave no picture to record".to_string()),
                };
                if result.is_err() {
                    let _ = std::fs::remove_file(&part);
                }
                let _ = reply.send(result);
                return;
            }
        }
    }
    // The test ended with no result.
    drop(file);
    let _ = std::fs::remove_file(&part);
}

fn keep(
    folder: &Path,
    part: &Path,
    mut file: Encoder,
    last: &Frame,
    news: bool,
    mut end: f64,
) -> Result<u32, String> {
    if news {
        file.add(last, end)?;
        end += LAST_SHOWS;
    }
    file.finish(end)?;
    // Without a poster the card shows the play mark alone.
    let _ = last.save_png(&folder.join("video.png"));
    std::fs::rename(part, folder.join("video.mp4")).map_err(|error| error.to_string())?;
    Ok(end.round().max(1.0) as u32)
}

#[cfg(target_os = "macos")]
use encode::Encoder;

/// No system encoder is used elsewhere yet: the page says it records none.
#[cfg(not(target_os = "macos"))]
struct Encoder;

#[cfg(not(target_os = "macos"))]
impl Encoder {
    fn new(_: &Path, _: &Frame) -> Result<Self, String> {
        Err("videos are not written on this system".into())
    }

    fn add(&mut self, _: &Frame, _: f64) -> Result<(), String> {
        Ok(())
    }

    fn finish(self, _: f64) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "test-0123456789abcdef0123456789abcdef";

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

    #[test]
    fn a_test_without_a_result_leaves_no_video() {
        let dir = tempfile::tempdir().unwrap();
        assert!(TestVideoWriter::start(dir.path(), "../fora").is_err());
        let writer = TestVideoWriter::start(dir.path(), ID).unwrap();
        writer.frame(page(250, 0));
        drop(writer);
        let folder = dir.path().join(ID);
        for _ in 0..100 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            if std::fs::read_dir(&folder).unwrap().next().is_none() {
                break;
            }
        }
        assert!(!folder.join("video.mp4").exists());
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_file_plays_as_long_as_it_says_and_fits_a_comment() {
        let dir = tempfile::tempdir().unwrap();
        let writer = TestVideoWriter::start(dir.path(), ID).unwrap();
        for step in 0..12 {
            writer.frame(page(250, step * 20));
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
        // A page of another size goes in the same video.
        writer.frame(Frame {
            width: 200,
            height: 500,
            stride: 800,
            pixels: vec![90; 800 * 500],
        });
        std::thread::sleep(std::time::Duration::from_millis(60));
        let seconds = futures::executor::block_on(writer.finish()).unwrap().unwrap();
        let folder = dir.path().join(ID);
        let video = folder.join("video.mp4");
        let length = crate::data::video::duration(&video).expect("a movie header");
        assert!((length - f64::from(seconds)).abs() <= 0.6, "{length} {seconds}");
        assert!(std::fs::metadata(&video).unwrap().len() < 1024 * 1024);
        assert!(image::image_dimensions(folder.join("video.png")).is_ok());
        assert!(!folder.join("video.part.mp4").exists());
    }

    #[test]
    fn a_page_that_never_drew_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let writer = TestVideoWriter::start(dir.path(), ID).unwrap();
        assert!(futures::executor::block_on(writer.finish()).unwrap().is_err());
    }
}
