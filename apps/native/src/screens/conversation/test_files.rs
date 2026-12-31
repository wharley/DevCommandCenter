//! A test that ran on a machine has its pictures and its video there: they
//! come to this Mac's own folder when its card is on screen, and with the
//! machine away the card says so and brings them once it is back.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

use dcc_core::domain::test_proof::TestVideoState;
use dcc_core::domain::test_run::TestRun;
use gpui::Context;

use super::ConversationView;
use super::image::forget_size;
use super::test_proof::Kept;
use crate::data::desktop_api::DesktopApi;
use crate::data::machine_places;
use crate::data::task_place::TaskPlace;
use crate::data::test_runs::{is_ours, shots, video};

const RETRY: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Bringing {
    Now,
    /// The machine does not answer.
    Away,
    /// All it still had is here.
    Done,
}

#[derive(Default)]
pub(super) struct TestFiles(RefCell<HashMap<String, Bringing>>);

impl ConversationView {
    /// The machine this conversation runs on, by id and name.
    pub(super) fn test_machine(&self) -> Option<(String, String)> {
        let session = self.data.as_ref()?.session_id.as_deref()?;
        let id = TaskPlace::machine_of_session(session)?;
        let name = machine_places::of_machine(&id).name;
        Some((id, name))
    }

    /// What is being done about the files `kept` misses; none when they are
    /// all here, or are not a machine's.
    pub(super) fn bring_test(
        &self,
        run: &TestRun,
        kept: &[Kept],
        cx: &mut Context<Self>,
    ) -> Option<Bringing> {
        let has_video = run.video.state == TestVideoState::Kept;
        let wanted = shots(run).len() + usize::from(has_video);
        if kept.len() >= wanted || !is_ours(&run.id) {
            return None;
        }
        let (machine, _) = self.test_machine()?;
        if let Some(state) = self.test_files.0.borrow().get(&run.id) {
            return Some(*state);
        }
        let said = |state| self.test_files.0.borrow_mut().insert(run.id.clone(), state);
        said(Bringing::Now);
        let run = run.clone();
        cx.spawn(async move |this, cx| {
            loop {
                let (machine_id, id, pictures) = (machine.clone(), run.id.clone(), run.shots);
                let brought = cx
                    .background_executor()
                    .spawn(async move {
                        // Tests never reach this computer's running DCC.
                        let api = (!cfg!(test)).then(DesktopApi::load).flatten()?;
                        api.bring_test_files(&machine_id, &id, pictures, has_video).ok()
                    })
                    .await
                    .is_some();
                let state = if brought { Bringing::Done } else { Bringing::Away };
                let alive = this.update(cx, |view, cx| {
                    if brought {
                        let poster = video(&run).map(|(_, poster)| poster);
                        for path in shots(&run).into_iter().chain(poster) {
                            forget_size(&path.to_string_lossy(), cx);
                        }
                    }
                    view.test_files.0.borrow_mut().insert(run.id.clone(), state);
                    cx.notify();
                });
                if brought || alive.is_err() || cfg!(test) {
                    return;
                }
                loop {
                    cx.background_executor().timer(RETRY).await;
                    if this.upgrade().is_none() {
                        return;
                    }
                    if machine_places::of_machine(&machine).connected {
                        break;
                    }
                }
            }
        })
        .detach();
        Some(Bringing::Now)
    }

    #[cfg(test)]
    pub(super) fn bringing(&self, id: &str) -> Option<Bringing> {
        self.test_files.0.borrow().get(id).copied()
    }

    #[cfg(test)]
    pub(super) fn show_bringing(&self, id: &str, state: Bringing) {
        self.test_files.0.borrow_mut().insert(id.into(), state);
    }
}
