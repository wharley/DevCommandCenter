//! A message on its way out of the composer: the first of a task, one to a
//! conversation, a follow-up. The field goes the moment it leaves, and comes
//! back if it fails; one whose files are still going to the task's machine
//! waits for them first (`uploads`).

use gpui::{Context, SharedString};

use super::uploads::After;
use super::{Busy, Composer, ComposerEvent, Sent, drafts, report};
use crate::data::desktop_api::ApiError;
use crate::i18n::Translate;
use crate::ui::Toaster;

/// What became of it.
pub(super) enum Landed {
    /// A turn started.
    Started,
    /// Queued, or taken by the running turn.
    FollowUp,
    /// Guidance that came as the turn wrapped up: queued instead.
    SteerQueued,
}

pub(super) struct Launch {
    /// The conversation it was written in.
    pub key: Option<String>,
    pub busy: Busy,
    pub from_field: bool,
    pub failure: SharedString,
    /// The calls, off the UI's thread; told whether it waited for files.
    pub work: Box<dyn FnOnce(bool) -> Result<Landed, ApiError> + Send>,
}

impl Composer {
    pub(super) fn launch(&mut self, launch: Launch, cx: &mut Context<Self>) {
        if launch.from_field && self.files_going() {
            return self.wait_for_files(After::Launch(launch), cx);
        }
        self.leave(launch, false, cx);
    }

    /// It goes now. After a wait, the person may be in another conversation:
    /// that one's field and buttons stay as they are.
    pub(super) fn leave(&mut self, launch: Launch, waited: bool, cx: &mut Context<Self>) {
        let Launch {
            key,
            busy,
            from_field,
            failure,
            work,
        } = launch;
        let here = !waited || self.still_on(&key);
        let sent = from_field.then(|| {
            if here {
                self.take_field(cx)
            } else {
                self.take_draft(key.clone(), cx)
            }
        });
        if here {
            self.busy = Some(busy);
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { work(waited) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if here {
                    this.busy = None;
                }
                match result {
                    Ok(Landed::Started) => {
                        crate::data::ux_metrics::record("first_prompt");
                        // The turn is on its way: the stop button shows until
                        // the history says otherwise.
                        if this.still_on(&key) {
                            this.session.running = true;
                        }
                    }
                    Ok(Landed::FollowUp) => {}
                    Ok(Landed::SteerQueued) => {
                        Toaster::info(cx.t("composer.followUp.steerQueued"), cx)
                    }
                    Err(error) => {
                        if let Some(sent) = sent {
                            this.restore_field(sent, cx);
                        }
                        report(error, failure, cx);
                    }
                }
                cx.emit(ComposerEvent::Refresh);
                cx.notify();
            });
        })
        .detach();
    }

    /// The draft of a conversation that is not the one on screen.
    fn take_draft(&mut self, key: Option<String>, cx: &mut Context<Self>) -> Sent {
        let text = key.as_ref().and_then(|key| self.drafts.remove(key));
        if text.is_some() {
            drafts::save_later(self.drafts.clone(), cx);
        }
        Sent {
            key,
            text: text.unwrap_or_default(),
            quote: None,
        }
    }
}
