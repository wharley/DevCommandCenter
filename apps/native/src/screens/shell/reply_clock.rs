//! The agents' proposed replies on screen (`dcc_core::domain::agent_reply`):
//! once a minute it reads them from DCC's database (a small table) into the
//! `Replies` global the conversation reads, so a reply sent from the phone
//! leaves the desktop's conversation too.

use std::time::Duration;

use gpui::{AppContext, Context, Task};

use super::Shell;
use crate::data::agent_replies::{Replies, read};

const EVERY: Duration = Duration::from_secs(60);

pub struct ReplyClock {
    _tick: Option<Task<()>>,
}

impl ReplyClock {
    pub fn new(cx: &mut Context<Self>) -> Self {
        // Tests set the replies themselves; a test never reads the real desktop.
        let tick = (!cfg!(test)).then(|| {
            cx.spawn(async move |this, cx| {
                loop {
                    let list = cx.background_executor().spawn(async { read() }).await;
                    if this
                        .update(cx, |_, cx| cx.set_global(Replies { list }))
                        .is_err()
                    {
                        break;
                    }
                    cx.background_executor().timer(EVERY).await;
                }
            })
        });
        Self { _tick: tick }
    }
}

pub(super) fn start(cx: &mut Context<Shell>) -> gpui::Entity<ReplyClock> {
    cx.new(ReplyClock::new)
}
