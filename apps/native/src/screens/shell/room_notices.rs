//! Tucano's notices for the team: a resident agent asking for an approval,
//! asking a question, finishing or stopping in its conversation is told while the person looks elsewhere. It rides on the
//! sidebar's own reads (`RoomWatch`), reads only a moved conversation's last
//! turn, off the UI thread, and delivers by Compozy's rules — a request at
//! once and alone, turns that end within `BATCH` as one ("Dev e QA
//! terminaram"):
//! - DCC in the back: a system notification with the agent's name and face
//!   (requests bounce the Dock once); coming back to DCC within
//!   `RETURN_WINDOW`, without having moved elsewhere since, opens the team's
//!   conversation;
//! - DCC in front, it not in sight: a toast with "Abrir sala";
//! - the team's conversation, the agent's "Conversa" or the conversation
//!   itself on screen:
//!   nothing.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dcc_core::domain::room_notice::{RoomNotice, notice_of};
use gpui::{AnyWindowHandle, App, Context, Window};

use super::{Shell, Surface};
use crate::data::agent_place::machine_of;
use crate::data::conversation_source::Source;
use crate::data::room_notices_pref::RoomNoticesPref;
use crate::data::room_watch::{BATCH, Notice, Offered, Probe, RoomWatch};
use crate::i18n::{Args, Translate};
use crate::screens::agent_page::RoomOnScreen;
use crate::ui::Toaster;

/// Coming back to DCC this soon after a system notice opens its room.
const RETURN_WINDOW: Duration = Duration::from_secs(120);
/// How long the toast stays.
const TOAST_LIFETIME: Duration = Duration::from_secs(8);

/// Reads what a moved conversation holds. Blocking: called off the UI thread.
pub(super) type Reader = Arc<dyn Fn(&Probe) -> Option<RoomNotice> + Send + Sync>;

/// What the main area shows, to tell whether the person moved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct View {
    surface: Surface,
    room: Option<RoomOnScreen>,
    session: Option<String>,
}

/// The last notice posted to the system.
struct Away {
    at: Instant,
    view: View,
    /// The computer whose team it told of.
    place: Option<String>,
}

/// Whether coming back at `now` to `view` opens the room `away` told of.
fn opens_on_return(away_at: Instant, away_view: &View, now: Instant, view: &View) -> bool {
    now.duration_since(away_at) <= RETURN_WINDOW && away_view == view
}

pub(super) struct RoomNotices {
    watch: RoomWatch,
    reader: Reader,
    away: Option<Away>,
    window: AnyWindowHandle,
}

impl RoomNotices {
    pub(super) fn new(window: AnyWindowHandle) -> Self {
        let db = (!cfg!(test)).then(crate::data::loader::database_path);
        Self::with_reader(window, Arc::new(move |probe| read(db.as_ref()?, probe)))
    }

    pub(super) fn with_reader(window: AnyWindowHandle, reader: Reader) -> Self {
        Self {
            watch: RoomWatch::default(),
            reader,
            away: None,
            window,
        }
    }
}

/// The conversation's last turn, read where it runs.
fn read(db: &PathBuf, probe: &Probe) -> Option<RoomNotice> {
    let events = Source::of_session(db, &probe.session_id)
        .last_turn(&probe.session_id)
        .ok()?;
    notice_of(&events, &probe.session_id, probe.waiting)
}

impl Shell {
    /// A sidebar read: what moved in the rooms is read, and what was held
    /// back past its window goes out.
    pub(super) fn watch_rooms(&mut self, cx: &mut Context<Self>) {
        let muted = !RoomNoticesPref::enabled(cx);
        // This computer's agents are paused; a machine's go on.
        let paused = cx
            .try_global::<crate::data::agent_triggers::AgentTriggers>()
            .is_some_and(|triggers| triggers.paused());
        let sidebar = self.sidebar.read(cx);
        let mut probes = self.room_notices.watch.observe(sidebar.everyone(), muted);
        probes.retain(|probe| !paused || machine_of(&probe.agent_id).is_some());
        if probes.is_empty() {
            return;
        }
        let reader = self.room_notices.reader.clone();
        cx.spawn(async move |this, cx| {
            let found: Vec<Notice> = cx
                .background_executor()
                .spawn(async move {
                    probes
                        .into_iter()
                        .filter_map(|probe| {
                            let notice = reader(&probe)?;
                            Some(Notice { probe, notice })
                        })
                        .collect()
                })
                .await;
            let _ = this.update(cx, |shell, cx| {
                for notice in found {
                    match shell.room_notices.watch.offer(notice) {
                        Offered::Now(notice) => shell.deliver_room_notices(vec![notice], cx),
                        Offered::Joined { opened: true } => shell.close_batch_later(cx),
                        Offered::Joined { opened: false } | Offered::Quiet => {}
                    }
                }
            });
        })
        .detach();
    }

    /// The ends joined since now go out together once `BATCH` passed.
    fn close_batch_later(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(BATCH).await;
            let _ = this.update(cx, |shell, cx| {
                let batch = shell.room_notices.watch.close_batch();
                shell.deliver_room_notices(batch, cx);
            });
        })
        .detach();
    }

    /// One notice for `notices`: a request alone, or a batch of ends.
    fn deliver_room_notices(&mut self, mut notices: Vec<Notice>, cx: &mut Context<Self>) {
        if crate::data::foreground::is_foreground(cx) {
            // What the person already looks at stays quiet.
            notices.retain(|notice| !self.in_sight(&notice.probe, cx));
        }
        let Some(first) = notices.first() else {
            return;
        };
        let asks = first.notice.asks();
        let place = machine_of(&first.probe.agent_id).map(str::to_string);
        let face = self
            .sidebar
            .read(cx)
            .agent(&first.probe.agent_id)
            .map(|agent| crate::agent::FaceFile::new(&agent.avatar, asks));
        let (title, body) = batch_text(&notices, cx);
        if !crate::data::foreground::is_foreground(cx) {
            crate::ui::attention::notify_agent(&title, &body, asks, face);
            self.room_notices.away = Some(Away {
                at: Instant::now(),
                view: self.view(cx),
                place,
            });
            return;
        }
        let (shell, window) = (cx.entity().downgrade(), self.room_notices.window);
        Toaster::info_action(
            title,
            body,
            cx.t("agents.notices.openRoom"),
            TOAST_LIFETIME,
            move |cx: &mut App| {
                let (shell, place) = (shell.clone(), place.clone());
                let _ = window.update(cx, |_, window, cx| {
                    let _ = shell.update(cx, |shell, cx| {
                        shell.open_room_from_notice(place, window, cx)
                    });
                });
            },
            cx,
        );
    }

    /// DCC came back to the front: the room of the last system notice
    /// opens, when it came recently and the person has not moved since.
    pub(super) fn room_notice_returned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(away) = self.room_notices.away.take() else {
            return;
        };
        if opens_on_return(away.at, &away.view, Instant::now(), &self.view(cx)) {
            self.open_room_from_notice(away.place, window, cx);
        }
    }

    /// The conversation of the team that lives on `place`.
    fn open_room_from_notice(
        &mut self,
        place: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_agents(window, cx);
        if let Some((page, _)) = &self.agent_page {
            page.update(cx, |page, cx| page.open_team(place, cx));
        }
    }

    fn view(&self, cx: &App) -> View {
        View {
            surface: self.surface,
            room: (self.surface == Surface::Agent)
                .then_some(self.agent_page.as_ref())
                .flatten()
                .and_then(|(page, _)| page.read(cx).room_on_screen(cx)),
            session: (self.surface == Surface::Conversation)
                .then(|| self.conversation.read(cx).shown_session())
                .flatten(),
        }
    }

    /// Whether the person already looks at that agent's room conversation.
    fn in_sight(&self, probe: &Probe, cx: &App) -> bool {
        let view = self.view(cx);
        view.session.as_deref() == Some(probe.session_id.as_str())
            || view.room.is_some_and(|room| room.shows(&probe.agent_id))
    }

    #[cfg(test)]
    pub(super) fn set_room_reader(&mut self, reader: Reader) {
        self.room_notices = RoomNotices::with_reader(self.room_notices.window, reader);
    }
}

/// One notice's text, or the batch's: "Dev e QA terminaram" over a line
/// per end.
fn batch_text(notices: &[Notice], cx: &App) -> (String, String) {
    if let [one] = notices {
        return notice_text(one, cx);
    }
    let mut names: Vec<String> = Vec::new();
    for notice in notices {
        if !names.contains(&notice.probe.agent_name) {
            names.push(notice.probe.agent_name.clone());
        }
    }
    let title = match names.as_slice() {
        [one] => cx
            .t_with(
                "agents.notices.done",
                &Args::default().with("agent", one.clone()),
            )
            .to_string(),
        _ if names.len() <= 3 => {
            let and = cx.t("agents.room.and").to_string();
            cx.t_with(
                "agents.notices.doneMany",
                &Args::default().with(
                    "names",
                    crate::screens::agent_page::names_list(&names, &and),
                ),
            )
            .to_string()
        }
        _ => cx
            .t_with(
                "agents.notices.doneCount",
                &Args::default().with("count", names.len().to_string()),
            )
            .to_string(),
    };
    let body = notices
        .iter()
        .map(|notice| {
            let said = match &notice.notice {
                RoomNotice::Done { first_line, .. } => first_line.clone(),
                RoomNotice::Stopped { reason, .. } => {
                    let stopped = cx.t("agents.notices.stoppedShort").to_string();
                    match reason {
                        Some(reason) => format!("{stopped} · {reason}"),
                        None => stopped,
                    }
                }
                other => {
                    notice_text(
                        &Notice {
                            probe: notice.probe.clone(),
                            notice: other.clone(),
                        },
                        cx,
                    )
                    .1
                }
            };
            format!("{}: {said}", notice.probe.agent_name)
        })
        .collect::<Vec<_>>()
        .join("\n");
    (title, body)
}

/// The notice's title and body, in the person's language.
fn notice_text(notice: &Notice, cx: &App) -> (String, String) {
    let agent = Args::default().with("agent", notice.probe.agent_name.clone());
    match &notice.notice {
        RoomNotice::Approval { tool, detail, .. } => (
            cx.t_with("agents.notices.approval", &agent).to_string(),
            match detail {
                Some(detail) => format!("{tool} · {detail}"),
                None => tool.clone(),
            },
        ),
        RoomNotice::Question { text, .. } => (
            cx.t_with("agents.notices.question", &agent).to_string(),
            text.clone(),
        ),
        RoomNotice::Done { first_line, .. } => (
            cx.t_with("agents.notices.done", &agent).to_string(),
            first_line.clone(),
        ),
        RoomNotice::Stopped { reason, .. } => (
            cx.t_with("agents.notices.stopped", &agent).to_string(),
            reason.clone().unwrap_or_default(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coming_back_soon_to_the_same_screen_opens_the_room() {
        let view = View {
            surface: Surface::Conversation,
            room: None,
            session: Some("task".into()),
        };
        let at = Instant::now();
        assert!(opens_on_return(
            at,
            &view,
            at + Duration::from_secs(60),
            &view
        ));
        assert!(!opens_on_return(
            at,
            &view,
            at + RETURN_WINDOW + Duration::from_secs(1),
            &view
        ));
        let moved = View {
            surface: Surface::PullRequests,
            ..view.clone()
        };
        assert!(!opens_on_return(at, &view, at, &moved));
    }
}
