//! The video of a test that runs in this machine's browser, asked for as on
//! the Mac (`BridgeOpKind::Record`). The recorder is one more watcher of the
//! tab (`views`): it keeps the pictures that show something new
//! (`dcc_core::domain::test_video`) and, at the test's end, the machine's
//! converter makes an MP4 of them beside the test's pictures. It is held
//! while DCC signs an account in and while the person acts; what was drawn
//! before a hold ended is thrown away.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use dcc_core::domain::test_video::{Cut, Frame, LAST_SHOWS};
use serde_json::{json, Value};

use super::tabs::Scope;
use super::{person, Host};
use crate::browser_commands::recording::RecordStep;
use crate::http_api::{native_browser_bridge, BridgeReply};
use crate::machine_ffmpeg::Converter;
use crate::test_runs::{shots_folder, video_path};

const EVERY: Duration = Duration::from_millis(250);
/// After a hold, the page as it was then is still on its way here.
const SETTLE: Duration = Duration::from_millis(400);
/// Of what is left of `browser_recording::FINISH_WAIT` after the encoding.
const CONVERTER_WAIT: Duration = Duration::from_secs(25);
const MAX_WIDTH: u32 = 1280;

type Slot = Arc<Mutex<Option<Value>>>;
type Reply = Box<dyn FnOnce(Result<u32, String>) + Send>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    /// The person acts on the page.
    Person,
    /// DCC types an account in.
    SignIn,
}

enum Say {
    Hold(Hold, bool),
    Finish(Reply),
}

/// A test being recorded. Dropped before `Finish`, it leaves nothing.
pub(super) struct Recorder {
    test: String,
    /// Its place among the tab's watchers.
    pub(super) view: u64,
    say: mpsc::Sender<Say>,
}

impl Host {
    /// `BridgeOpKind::Record` for the page `token`.
    pub(super) fn record(&mut self, op_id: u64, token: u64, test: String, step: RecordStep) {
        let answer = move |result: Result<String, String>| {
            let (ok, raw, error) = match result {
                Ok(raw) => (true, Some(raw), None),
                Err(error) => (false, None, Some(error)),
            };
            native_browser_bridge().reply(op_id, BridgeReply { ok, raw, error });
        };
        let Some(scope) = self.tabs.scope_of_token(token) else {
            return answer(Err("browser is not open".into()));
        };
        let ours = self
            .recorders
            .get(&scope)
            .is_some_and(|recorder| recorder.test == test);
        match step {
            RecordStep::Start => {
                let started = self.start_recording(scope, test);
                answer(started.map(|()| "true".to_string()));
            }
            RecordStep::Pause | RecordStep::Resume if ours => {
                self.hold_recording(&scope, Hold::Person, step == RecordStep::Pause);
            }
            RecordStep::Discard if ours => self.stop_recording(&scope),
            RecordStep::Finish if ours => {
                if let Some(recorder) = self.recorders.get(&scope) {
                    let _ = recorder.say.send(Say::Finish(Box::new(move |kept| {
                        answer(kept.map(|seconds| json!({ "seconds": seconds }).to_string()));
                    })));
                }
                self.stop_recording(&scope);
            }
            RecordStep::Finish => answer(Err("nothing was being recorded".into())),
            _ => {}
        }
    }

    fn start_recording(&mut self, scope: Scope, test: String) -> Result<(), String> {
        self.stop_recording(&scope);
        let shots = shots_folder(Path::new(self.desktop.sessions.database_file()));
        let video = video_path(&shots, &test).ok_or("this test has no folder")?;
        let watched = self.views.watched(&scope);
        let watching = self.views.attach(scope.clone());
        let (say, said) = mpsc::channel();
        let (slot, home) = (watching.frame.clone(), self.home.clone());
        let started = std::thread::Builder::new()
            .name("test-video".into())
            .spawn(move || record(&slot, &said, &video, Converter::of(&home)));
        if let Err(error) = started {
            self.leave(watching.id);
            return Err(error.to_string());
        }
        self.recorders.insert(
            scope.clone(),
            Recorder {
                test,
                view: watching.id,
                say,
            },
        );
        // A panel already watching has the picture coming.
        if !watched {
            if let Some((cdp, session)) = self.page_of(&scope) {
                tokio::spawn(async move { person::watch_small(&cdp, &session, MAX_WIDTH).await });
            }
        }
        Ok(())
    }

    /// The tab closed, or the test ended.
    pub(super) fn stop_recording(&mut self, scope: &Scope) {
        if let Some(recorder) = self.recorders.remove(scope) {
            self.leave(recorder.view);
        }
    }

    fn hold_recording(&self, scope: &Scope, why: Hold, on: bool) {
        if let Some(recorder) = self.recorders.get(scope) {
            let _ = recorder.say.send(Say::Hold(why, on));
        }
    }

    /// DCC starts (`Some`: which account) or ends signing an account in:
    /// whoever watches sees it, and none of it is recorded.
    pub(super) fn signing_in(&mut self, token: u64, name: Option<String>) {
        if let Some(scope) = self.tabs.scope_of_token(token) {
            self.hold_recording(&scope, Hold::SignIn, name.is_some());
            self.views.signing_in(&scope, name);
        }
    }
}

/// The video's frames in a second.
const RATE: u32 = 10;

/// What is being kept of the page.
struct Kept {
    folder: PathBuf,
    cut: Cut,
    /// Each picture's file, and when it shows.
    pictures: Vec<(String, f64)>,
    written: Option<Frame>,
    latest: Option<(Vec<u8>, Frame)>,
}

impl Kept {
    /// A picture of the page now, `at` seconds into the test.
    fn take(&mut self, jpeg: Vec<u8>, at: f64) -> Result<(), String> {
        let Some(frame) = decoded(&jpeg) else {
            return Ok(());
        };
        let news = self
            .written
            .as_ref()
            .is_none_or(|written| !written.same_as(&frame));
        if news {
            if let Some(shows) = self.cut.place(at) {
                self.write(&jpeg, shows)?;
                self.written = Some(frame.clone());
            }
        }
        self.latest = Some((jpeg, frame));
        Ok(())
    }

    fn write(&mut self, jpeg: &[u8], shows: f64) -> Result<(), String> {
        let name = format!("{:05}.jpg", self.pictures.len() + 1);
        std::fs::write(self.folder.join(&name), jpeg).map_err(|error| error.to_string())?;
        self.pictures.push((name, shows));
        Ok(())
    }

    /// The list the converter reads, and where the video ends.
    fn list(&mut self) -> Result<(String, f64), String> {
        let mut end = self.cut.end();
        // Past the longest video, how it ended still shows.
        if let Some((jpeg, last)) = self.latest.take() {
            let news = self
                .written
                .as_ref()
                .is_none_or(|written| !written.same_as(&last));
            if news {
                self.write(&jpeg, end)?;
                end += LAST_SHOWS;
            }
            self.written = Some(last);
        }
        Ok((listed(&self.pictures, end), end))
    }
}

fn decoded(jpeg: &[u8]) -> Option<Frame> {
    let picture = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)
        .ok()?
        .into_rgba8();
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let frame = Frame {
        width,
        height,
        stride: width * 4,
        pixels: picture.into_raw(),
    };
    frame.is_whole().then_some(frame)
}

/// `ffconcat`: each picture and how long it shows. The last is said for each
/// frame of the video until the end: the converter shows a last picture for
/// one frame, whatever time it is given.
fn listed(pictures: &[(String, f64)], end: f64) -> String {
    let mut list = String::from("ffconcat version 1.0\n");
    for (at, (name, shows)) in pictures.iter().enumerate() {
        let Some((_, next)) = pictures.get(at + 1) else {
            let frames = ((end - shows) * f64::from(RATE)).ceil().max(1.0) as usize;
            let each = format!("file {name}\nduration {:.3}\n", 1.0 / f64::from(RATE));
            list.push_str(&each.repeat(frames));
            break;
        };
        list.push_str(&format!("file {name}\nduration {:.3}\n", next - shows));
    }
    list
}

/// The recorder's own thread, until the test ends.
fn record(slot: &Slot, said: &mpsc::Receiver<Say>, video: &Path, converter: Converter) {
    let Some(folder) = video.parent().map(|folder| folder.join("video.frames")) else {
        return;
    };
    let _ = std::fs::remove_dir_all(&folder);
    let mut failed = std::fs::create_dir_all(&folder)
        .err()
        .map(|error| error.to_string());
    let mut kept = Kept {
        folder: folder.clone(),
        cut: Cut::default(),
        pictures: Vec::new(),
        written: None,
        latest: None,
    };
    let started = Instant::now();
    let mut held: Vec<Hold> = Vec::new();
    let mut from = started;
    let mut next = started + EVERY;
    // Drawn and not yet looked at: a hold keeps only the last.
    let mut waiting: Option<Value> = None;
    let reply = loop {
        match said.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(Say::Hold(why, on)) => {
                held.retain(|one| *one != why);
                if on {
                    held.push(why);
                }
                from = Instant::now() + SETTLE;
                continue;
            }
            Ok(Say::Finish(reply)) => break Some(reply),
            Err(RecvTimeoutError::Disconnected) => break None,
            Err(RecvTimeoutError::Timeout) => next = Instant::now() + EVERY,
        }
        if let Some(frame) = slot.lock().ok().and_then(|mut slot| slot.take()) {
            waiting = Some(frame);
        }
        if failed.is_some() || !held.is_empty() || Instant::now() < from {
            continue;
        }
        if let Some(jpeg) = waiting.take().and_then(|frame| bytes(&frame)) {
            failed = kept.take(jpeg, started.elapsed().as_secs_f64()).err();
        }
    };
    if let Some(reply) = reply {
        if held.is_empty() && failed.is_none() {
            let last = slot.lock().ok().and_then(|mut slot| slot.take()).or(waiting);
            if let Some(jpeg) = last.and_then(|frame| bytes(&frame)) {
                failed = kept.take(jpeg, started.elapsed().as_secs_f64()).err();
            }
        }
        reply(match failed {
            Some(error) => Err(error),
            None => converter
                .ready(CONVERTER_WAIT)
                .and_then(|ffmpeg| encode(&ffmpeg, &mut kept, video)),
        });
    }
    let _ = std::fs::remove_dir_all(&folder);
}

fn bytes(frame: &Value) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD
        .decode(frame["data"].as_str()?)
        .ok()
}

/// H.264 in an MP4, what GitHub plays in every browser, small enough for it
/// (10 MB) at the longest.
fn encode(ffmpeg: &Path, kept: &mut Kept, video: &Path) -> Result<u32, String> {
    let (list, end) = kept.list()?;
    let first = kept.pictures.first().ok_or("the page gave no picture to record")?;
    let (width, height) = image::image_dimensions(kept.folder.join(&first.0))
        .map(|size| video_size(size.0, size.1))
        .map_err(|error| error.to_string())?;
    std::fs::write(kept.folder.join("list"), list).map_err(|error| error.to_string())?;
    let part = kept.folder.join("video.mp4");
    // A panel that starts watching changes the page's size.
    let fit = format!(
        "scale={width}:{height}:force_original_aspect_ratio=decrease:out_range=tv,\
         pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:white,setsar=1,format=yuv420p"
    );
    let output = Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error", "-y", "-f", "concat", "-i"])
        .arg(kept.folder.join("list"))
        .args(["-vf", &fit, "-fps_mode", "cfr", "-r", &RATE.to_string(), "-an"])
        .args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "26"])
        .args(["-maxrate", "300k", "-bufsize", "3M", "-threads", "2"])
        .args(["-t", &format!("{end:.3}"), "-movflags", "+faststart"])
        .arg(&part)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        return Err(said.lines().last().unwrap_or("the video was not written").to_string());
    }
    if let Some(last) = &kept.written {
        // Without a poster the card shows no video: it is part of it.
        save_poster(last, &video.with_extension("png"))?;
    }
    std::fs::rename(&part, video).map_err(|error| error.to_string())?;
    Ok(end.round().max(1.0) as u32)
}

/// At most `MAX_WIDTH` wide, both sides even.
fn video_size(width: u32, height: u32) -> (u32, u32) {
    let shown = width.min(MAX_WIDTH).max(2);
    let tall = (f64::from(height) * f64::from(shown) / f64::from(width.max(1))).round() as u32;
    (shown & !1, (tall & !1).max(2))
}

fn save_poster(frame: &Frame, path: &Path) -> Result<(), String> {
    let picture = image::RgbaImage::from_raw(
        frame.width as u32,
        frame.height as u32,
        frame.pixels.clone(),
    )
    .ok_or("the poster could not be made")?;
    picture.save(path).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: u32, height: u32, shade: u8) -> Value {
        let mut jpeg = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            width,
            height,
            image::Rgb([shade, 120, 90]),
        ))
        .write_to(&mut std::io::Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
        .unwrap();
        json!({ "data": base64::engine::general_purpose::STANDARD.encode(jpeg) })
    }

    struct Running {
        slot: Slot,
        say: Option<mpsc::Sender<Say>>,
        thread: std::thread::JoinHandle<()>,
        video: PathBuf,
        _dir: tempfile::TempDir,
    }

    /// With `ffmpeg` as the machine's converter; none: a machine without.
    fn running(ffmpeg: Option<&Path>) -> Running {
        let dir = tempfile::tempdir().unwrap();
        let tools = dcc_infra::machine_audio::tools_dir(dir.path());
        std::fs::create_dir_all(&tools).unwrap();
        #[cfg(unix)]
        if let Some(ffmpeg) = ffmpeg {
            std::os::unix::fs::symlink(ffmpeg, tools.join("ffmpeg")).unwrap();
        }
        let video = dir.path().join("test-x/video.mp4");
        let slot = Slot::default();
        let (say, said) = mpsc::channel();
        let converter = Converter::of(dir.path());
        let (frames, file) = (slot.clone(), video.clone());
        let thread = std::thread::spawn(move || record(&frames, &said, &file, converter));
        Running {
            slot,
            say: Some(say),
            thread,
            video,
            _dir: dir,
        }
    }

    impl Running {
        fn draws(&self, frame: Value) {
            *self.slot.lock().unwrap() = Some(frame);
            std::thread::sleep(EVERY * 2);
        }

        fn frames(&self) -> usize {
            let folder = self.video.with_file_name("video.frames");
            std::fs::read_dir(folder).map_or(0, |files| files.count())
        }

        fn says(&self, say: Say) {
            self.say.as_ref().unwrap().send(say).unwrap();
        }
    }

    #[test]
    fn nothing_drawn_during_a_hold_is_kept() {
        let mut run = running(None);
        run.draws(picture(320, 200, 10));
        assert_eq!(run.frames(), 1);
        run.draws(picture(320, 200, 10));
        assert_eq!(run.frames(), 1, "the same page again");
        run.says(Say::Hold(Hold::Person, true));
        run.says(Say::Hold(Hold::SignIn, true));
        run.draws(picture(320, 200, 240));
        run.says(Say::Hold(Hold::SignIn, false));
        std::thread::sleep(SETTLE + EVERY * 2);
        assert_eq!(run.frames(), 1, "the person still has it");
        run.draws(picture(320, 200, 120));
        run.says(Say::Hold(Hold::Person, false));
        std::thread::sleep(SETTLE + EVERY * 2);
        assert_eq!(run.frames(), 2, "the page as they left it");
        // Discarded: nothing is left.
        drop(run.say.take());
        run.thread.join().unwrap();
        assert!(!run.video.exists() && !run.video.with_file_name("video.frames").exists());
    }

    #[test]
    fn the_list_says_how_long_each_picture_shows() {
        let pictures = [("00001.jpg".to_string(), 0.0), ("00002.jpg".to_string(), 1.2)];
        assert_eq!(
            listed(&pictures, 1.4),
            "ffconcat version 1.0\nfile 00001.jpg\nduration 1.200\nfile 00002.jpg\nduration 0.100\nfile 00002.jpg\nduration 0.100\n"
        );
        assert_eq!(video_size(2560, 1601), (1280, 800));
        assert_eq!(video_size(391, 843), (390, 842));
    }

    /// Where there is an ffmpeg at hand: a whole recording, with a panel
    /// that changes the page's size in the middle.
    #[test]
    fn a_recording_becomes_a_video_and_its_poster() {
        let Some(ffmpeg) = ["/opt/homebrew/bin/ffmpeg", "/usr/bin/ffmpeg"]
            .map(Path::new)
            .into_iter()
            .find(|path| path.is_file())
        else {
            return;
        };
        let run = running(Some(ffmpeg));
        run.draws(picture(1280, 800, 10));
        run.draws(picture(900, 700, 240));
        let (reply, kept) = mpsc::channel();
        run.says(Say::Finish(Box::new(move |result| {
            let _ = reply.send(result);
        })));
        let seconds = kept.recv_timeout(Duration::from_secs(30)).unwrap().unwrap();
        assert!((1..=4).contains(&seconds), "{seconds}");
        run.thread.join().unwrap();
        // How it ended stays on screen, not for one frame.
        let told = Command::new(ffmpeg).arg("-i").arg(&run.video).output().unwrap();
        let told = String::from_utf8_lossy(&told.stderr).into_owned();
        let length = told.split("Duration: 00:00:").nth(1).unwrap()[..5].parse::<f64>();
        assert!(length.unwrap() >= LAST_SHOWS + 0.1, "{told}");
        let video = std::fs::read(&run.video).unwrap();
        assert_eq!(&video[4..8], b"ftyp");
        assert_eq!(
            image::image_dimensions(run.video.with_extension("png")).unwrap(),
            (900, 700)
        );
        assert!(!run.video.with_file_name("video.frames").exists());
    }
}
