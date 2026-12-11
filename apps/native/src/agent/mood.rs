//! The mascot as the agent itself is (the team, the agent's page), not one
//! of its sessions: asleep while nothing wakes it, watching once a trigger
//! is on — blinking now and then — reading while it reads a pull request,
//! and the session states otherwise (working, needs you, result ready).
//!
//! What moves costs little: watching swaps its eyes for a blink a few times
//! a minute (`MascotBlink`, only while DCC is in front); working, needing
//! the person and done loop on the shared clock; asleep is still.

use dcc_core::domain::agent::AgentAvatar;
use gpui::{App, Global, Window, prelude::*};

use super::avatar::mascot;
use super::clay::{Badge, Pose};
use crate::data::agents::AgentState;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mood {
    /// Nothing wakes it: no trigger on, nothing going on.
    Asleep,
    /// A trigger is on and nothing is going on.
    Watching,
    /// It reads a pull request (a review in the background).
    Reading,
    Working,
    NeedsYou,
    Done,
}

impl Mood {
    /// The agent's state, with what only the agent knows: whether a
    /// trigger is on and whether it is reading.
    pub fn of(state: AgentState, watching: bool, reading: bool) -> Self {
        match state {
            AgentState::NeedsYou => Self::NeedsYou,
            AgentState::Done => Self::Done,
            AgentState::Working if reading => Self::Reading,
            AgentState::Working => Self::Working,
            AgentState::Idle if watching => Self::Watching,
            AgentState::Idle => Self::Asleep,
        }
    }

    /// `agents.mood.*`
    pub fn i18n_key(self) -> &'static str {
        match self {
            Self::Asleep => "agents.mood.asleep",
            Self::Watching => "agents.mood.watching",
            Self::Reading => "agents.mood.reading",
            Self::Working => "agents.state.working",
            Self::NeedsYou => "agents.state.needsYou",
            Self::Done => "agents.state.done",
        }
    }

    /// How the mascot shows it: reading is working with the eyes on the
    /// lines; asleep wears the moon.
    fn pose(self) -> (Pose, Option<Badge>) {
        match self {
            Self::Asleep => (Pose::Asleep, Some(Badge::Asleep)),
            Self::Watching => (Pose::Idle, None),
            Self::Reading | Self::Working => (Pose::Working, Some(Badge::Running)),
            Self::NeedsYou => (Pose::NeedsYou, Some(Badge::NeedsYou)),
            Self::Done => (Pose::Done, Some(Badge::Done)),
        }
    }
}

/// The blink every watching mascot shows for a moment.
#[derive(Clone, Copy, Debug, Default)]
pub struct MascotBlink(pub bool);

impl Global for MascotBlink {}

/// Whether watching mascots have their eyes closed this instant.
pub fn blinking(cx: &App) -> bool {
    cx.try_global::<MascotBlink>().is_some_and(|blink| blink.0)
}

#[derive(IntoElement)]
pub struct MoodAvatarView {
    id: gpui::ElementId,
    avatar: AgentAvatar,
    mood: Mood,
    size: f32,
}

impl MoodAvatarView {
    pub fn new(
        id: impl Into<gpui::ElementId>,
        avatar: &AgentAvatar,
        mood: Mood,
        size: f32,
    ) -> Self {
        Self {
            id: id.into(),
            avatar: avatar.clone(),
            mood,
            size,
        }
    }
}

impl RenderOnce for MoodAvatarView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let blink = self.mood == Mood::Watching && blinking(cx);
        mascot(
            self.id,
            &self.avatar,
            self.mood.pose(),
            blink,
            self.size,
            window,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mood_follows_the_agent_its_triggers_and_its_reading() {
        assert_eq!(Mood::of(AgentState::Idle, false, false), Mood::Asleep);
        assert_eq!(Mood::of(AgentState::Idle, true, false), Mood::Watching);
        assert_eq!(Mood::of(AgentState::Working, true, true), Mood::Reading);
        assert_eq!(Mood::of(AgentState::Working, false, false), Mood::Working);
        assert_eq!(Mood::of(AgentState::NeedsYou, true, true), Mood::NeedsYou);
        assert_eq!(Mood::of(AgentState::Done, false, true), Mood::Done);
    }

    #[test]
    fn each_mood_has_the_mockups_pose_and_badge() {
        assert_eq!(Mood::Asleep.pose(), (Pose::Asleep, Some(Badge::Asleep)));
        assert_eq!(Mood::Watching.pose(), (Pose::Idle, None));
        assert_eq!(Mood::Reading.pose(), Mood::Working.pose());
        assert_eq!(Mood::NeedsYou.pose().1, Some(Badge::NeedsYou));
        assert_eq!(Mood::Done.pose(), (Pose::Done, Some(Badge::Done)));
    }
}
