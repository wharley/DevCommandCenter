//! A test's video, asked for by the desktop (`BridgeOpKind::Record`): the
//! page's own frames, a few a second, to `data::test_video`. Held while DCC
//! signs an account in and while the person acts; what was asked before a
//! hold and arrives after it is thrown away.

use std::time::Duration;

use futures::FutureExt;
use gpui::{Context, Task};

use super::surface::BrowserSurface;
use crate::data::browser_bridge::RecordStep;
use crate::data::test_video::{Frame, TestVideoWriter};

const EVERY: Duration = Duration::from_millis(250);
/// A page that does not draw in this time is asked again.
const FRAME_WAIT: Duration = Duration::from_secs(3);
/// `browser_commands::recording::NOT_HERE`
const NOT_HERE: &str = "this Browser does not record";

pub(super) struct Recording {
    test: String,
    held: bool,
    /// Moves at each hold: a frame of before it is not of now.
    turn: u64,
    writer: TestVideoWriter,
    _frames: Task<()>,
}

impl BrowserSurface {
    pub(super) fn record(
        &mut self,
        op_id: u64,
        test: String,
        step: RecordStep,
        cx: &mut Context<Self>,
    ) {
        let ours = self
            .recording
            .as_ref()
            .is_some_and(|recording| recording.test == test);
        match step {
            RecordStep::Start => {
                let started = self.start_recording(test, cx);
                self.answer(op_id, started.map(|()| "true".to_string()));
            }
            RecordStep::Pause | RecordStep::Resume if ours => {
                if let Some(recording) = &mut self.recording {
                    recording.held = step == RecordStep::Pause;
                    recording.turn += 1;
                }
            }
            RecordStep::Discard if ours => self.recording = None,
            RecordStep::Finish => {
                let Some(recording) = self.recording.take().filter(|_| ours) else {
                    self.answer(op_id, Err("nothing was being recorded".into()));
                    return;
                };
                let writing = cx
                    .background_executor()
                    .spawn(async move { recording.writer.finish().await });
                cx.spawn(async move |this, cx| {
                    let kept = writing
                        .await
                        .unwrap_or_else(|_| Err("the video was cancelled".into()))
                        .map(|seconds| format!(r#"{{"seconds":{seconds}}}"#));
                    let _ = this.update(cx, |surface, _| surface.answer(op_id, kept));
                })
                .detach();
            }
            _ => {}
        }
    }

    fn start_recording(&mut self, test: String, cx: &mut Context<Self>) -> Result<(), String> {
        if !self.page.as_ref().is_some_and(|page| page.records()) {
            return Err(NOT_HERE.to_string());
        }
        let writer = TestVideoWriter::start(&crate::data::test_runs::shots_folder(), &test)?;
        let frames = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(EVERY).await;
                let Ok(asked) = this.update(cx, |surface, _| surface.ask_frame()) else {
                    return;
                };
                let Some((turn, frame)) = asked else {
                    continue;
                };
                let late = cx.background_executor().timer(FRAME_WAIT);
                let frame = futures::select_biased! {
                    frame = frame.fuse() => frame.ok().flatten(),
                    _ = late.fuse() => None,
                };
                let _ = this.update(cx, |surface, _| surface.take_frame(turn, frame));
            }
        });
        self.recording = Some(Recording {
            test,
            held: false,
            turn: 0,
            writer,
            _frames: frames,
        });
        Ok(())
    }

    /// Nothing is recorded now: held, or an account is being signed in.
    fn records_now(&self) -> Option<&Recording> {
        self.recording
            .as_ref()
            .filter(|recording| !recording.held && self.signing_in.is_none())
    }

    fn ask_frame(
        &self,
    ) -> Option<(u64, futures::channel::oneshot::Receiver<Option<Frame>>)> {
        let recording = self.records_now()?;
        let (reply, frame) = futures::channel::oneshot::channel();
        self.page.as_ref()?.frame(reply);
        Some((recording.turn, frame))
    }

    fn take_frame(&self, turn: u64, frame: Option<Frame>) {
        if let (Some(recording), Some(frame)) = (self.records_now(), frame) {
            if recording.turn == turn {
                recording.writer.frame(frame);
            }
        }
    }

    /// An account starts or ends being signed in: a new turn too.
    pub(super) fn recording_turns(&mut self) {
        if let Some(recording) = &mut self.recording {
            recording.turn += 1;
        }
    }
}
