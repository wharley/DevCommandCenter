//! Which resident agents' conversations moved between two sidebar
//! reads in a way the person may want to hear about (`room_notices`): one
//! that now waits on them, one whose turn just ended. The first read only
//! records what is already there; nothing is read while agents are paused or
//! the notices are off. What a moved conversation holds is read afterwards,
//! off the UI thread (`dcc_core::domain::room_notice`); here it is only
//! told once per request or turn, by Compozy's rules: a request (an
//! approval, a question) goes out at once and is never joined with another;
//! turns that end within `BATCH` of the first go out together, as one.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use dcc_core::domain::agent_conversation::home_project_id;
use dcc_core::domain::room_notice::RoomNotice;

use super::agent_place::machine_of;
use super::agents::{AgentRecord, AgentState};

/// Ends told within this of the first go out as one notice.
pub const BATCH: Duration = Duration::from_secs(5);

/// A conversation as one read saw it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Seen {
    state: Option<AgentState>,
    completed_at: Option<String>,
    updated_at: String,
}

impl Seen {
    fn open(&self) -> bool {
        matches!(
            self.state,
            Some(AgentState::Working) | Some(AgentState::NeedsYou)
        )
    }
}

/// A conversation to read for a notice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Probe {
    pub agent_id: String,
    pub agent_name: String,
    pub session_id: String,
    /// It waits on the person: read its request, not how it ended.
    pub waiting: bool,
}

/// A notice ready to deliver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub probe: Probe,
    pub notice: RoomNotice,
}

/// What `offer` did with a notice.
#[derive(Debug, PartialEq, Eq)]
pub enum Offered {
    /// Told already, or nothing to tell.
    Quiet,
    /// A request: deliver it now.
    Now(Notice),
    /// An end, joined to the batch; `opened` when it starts one, so its
    /// `BATCH` starts counting.
    Joined { opened: bool },
}

#[derive(Default)]
pub struct RoomWatch {
    /// None until the first read.
    seen: Option<HashMap<String, Seen>>,
    /// The computers those agents live on.
    computers: HashSet<Option<String>>,
    /// The request or turn last told, by conversation.
    told: HashMap<String, String>,
    /// Ends waiting for the batch to close.
    ending: Vec<Notice>,
}

/// What changed from `before` to `now` worth reading: `Some(true)` it waits
/// on the person anew, `Some(false)` its turn ended.
fn moved(before: &Seen, now: &Seen) -> Option<bool> {
    if now.state == Some(AgentState::NeedsYou) {
        let anew = before.state != now.state || before.updated_at != now.updated_at;
        return anew.then_some(true);
    }
    let finished = now.completed_at.is_some() && now.completed_at != before.completed_at;
    (!now.open() && (before.open() || finished)).then_some(false)
}

impl RoomWatch {
    /// Records the agents' conversations as read now and returns the
    /// ones to read; nothing on the first read or while `muted`.
    pub fn observe<'a>(
        &mut self,
        agents: impl IntoIterator<Item = &'a AgentRecord>,
        muted: bool,
    ) -> Vec<Probe> {
        // The computers read before: one read for the first time (paired now,
        // or answering for the first time) only records.
        let mut computers: HashSet<Option<String>> = HashSet::new();
        let mut now: HashMap<String, Seen> = HashMap::new();
        let mut probes = Vec::new();
        for agent in agents {
            let computer = machine_of(&agent.id).map(str::to_string);
            let known = self.computers.contains(&computer);
            computers.insert(computer);
            let home = home_project_id(&agent.id);
            for session in agent.sessions.iter().filter(|s| s.project_id == home) {
                let seen = Seen {
                    state: Some(session.state),
                    completed_at: session.completed_at.clone(),
                    updated_at: session.updated_at.clone(),
                };
                if let Some(before) = self.seen.as_ref().filter(|_| known) {
                    let before = before.get(&session.session_id).cloned().unwrap_or_default();
                    if let Some(waiting) = moved(&before, &seen).filter(|_| !muted) {
                        probes.push(Probe {
                            agent_id: agent.id.clone(),
                            agent_name: agent.name.clone(),
                            session_id: session.session_id.clone(),
                            waiting,
                        });
                    }
                }
                now.insert(session.session_id.clone(), seen);
            }
        }
        // Before the sidebar has read anything there is nothing to record.
        if self.seen.is_some() || !computers.is_empty() {
            self.seen = Some(now);
            self.computers = computers;
        }
        probes
    }

    /// What to do with `notice`: once per request or turn; a request goes
    /// out now, an end joins the batch.
    pub fn offer(&mut self, notice: Notice) -> Offered {
        let session = &notice.probe.session_id;
        if self.told.get(session).map(String::as_str) == Some(notice.notice.key()) {
            return Offered::Quiet;
        }
        self.told
            .insert(session.clone(), notice.notice.key().to_string());
        if notice.notice.asks() {
            return Offered::Now(notice);
        }
        let opened = self.ending.is_empty();
        self.ending.push(notice);
        Offered::Joined { opened }
    }

    /// The batch, closed: every end joined since it opened.
    pub fn close_batch(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.ending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::agents::AgentSession;

    fn agent(state: AgentState, completed: Option<&str>, at: &str) -> AgentRecord {
        AgentRecord {
            id: "dev".into(),
            name: "Dev".into(),
            preset: None,
            avatar: dcc_core::domain::agent::AgentAvatar {
                shape: "octopus".into(),
                accessory: "none".into(),
                color: "violet".into(),
                arms: 3,
                eyes: "round".into(),
            },
            provider_id: None,
            model: None,
            effort: None,
            kickoff_prompt: String::new(),
            role: String::new(),
            offer_prompt: String::new(),
            extra_instructions: String::new(),
            projects: Vec::new(),
            monthly_token_limit: None,
            tool_access: Default::default(),
            auto_start_tasks: false,
            may_call: Vec::new(),
            account_id: None,
            paths: Vec::new(),
            skills: Vec::new(),
            sessions: vec![AgentSession {
                session_id: "s".into(),
                workspace_id: "w".into(),
                state,
                completed_at: completed.map(str::to_string),
                project_id: home_project_id("dev"),
                title: None,
                updated_at: at.into(),
            }],
        }
    }

    fn notice(probe: &Probe, notice: RoomNotice) -> Notice {
        Notice {
            probe: probe.clone(),
            notice,
        }
    }

    fn done(turn: &str) -> RoomNotice {
        RoomNotice::Done {
            turn_id: turn.into(),
            first_line: "Pronto".into(),
        }
    }

    #[test]
    fn the_first_read_only_records() {
        let mut watch = RoomWatch::default();
        assert!(watch.observe(&[], false).is_empty());
        let waiting = agent(AgentState::NeedsYou, None, "1");
        assert!(
            watch
                .observe(std::slice::from_ref(&waiting), false)
                .is_empty()
        );
        assert!(watch.observe(&[waiting], false).is_empty(), "nothing moved");
    }

    #[test]
    fn a_machine_that_answers_for_the_first_time_only_records() {
        let mut watch = RoomWatch::default();
        let here = agent(AgentState::Idle, None, "1");
        watch.observe([&here], false);
        let there = |state, completed, at: &str| {
            let mut agent = agent(state, completed, at);
            agent.id = "dev@vps".into();
            agent.sessions[0].session_id = "s-vps".into();
            agent.sessions[0].project_id = home_project_id("dev@vps");
            agent
        };
        let done = there(AgentState::Done, Some("1"), "1");
        assert!(watch.observe([&here, &done], false).is_empty());
        let asks = there(AgentState::NeedsYou, None, "2");
        let probes = watch.observe([&here, &asks], false);
        assert_eq!(probes.len(), 1);
        assert_eq!(probes[0].agent_id, "dev@vps");
    }

    #[test]
    fn waiting_and_ending_are_read_but_not_while_paused() {
        let mut watch = RoomWatch::default();
        watch.observe(&[agent(AgentState::Idle, None, "1")], false);
        let probes = watch.observe(&[agent(AgentState::NeedsYou, None, "2")], false);
        assert_eq!(probes.len(), 1);
        assert!(probes[0].waiting);
        // A second request moves the conversation again.
        assert_eq!(
            watch
                .observe(&[agent(AgentState::NeedsYou, None, "3")], false)
                .len(),
            1
        );
        let ended = watch.observe(&[agent(AgentState::Done, Some("4"), "4")], false);
        assert_eq!(ended.len(), 1);
        assert!(!ended[0].waiting);
        // A turn that started and ended between two reads still counts.
        let quick = watch.observe(&[agent(AgentState::Done, Some("5"), "5")], false);
        assert_eq!(quick.len(), 1);
        // Paused: recorded, never read.
        assert!(
            watch
                .observe(&[agent(AgentState::NeedsYou, None, "6")], true)
                .is_empty()
        );
        assert!(
            watch
                .observe(&[agent(AgentState::NeedsYou, None, "6")], false)
                .is_empty(),
            "what moved while paused stays quiet"
        );
    }

    #[test]
    fn a_request_goes_out_at_once_and_ends_join_one_batch() {
        let mut watch = RoomWatch::default();
        watch.observe(&[agent(AgentState::Idle, None, "1")], false);
        let probe = watch.observe(&[agent(AgentState::Working, None, "2")], false);
        assert!(probe.is_empty(), "starting work tells nothing");
        let probe = watch
            .observe(&[agent(AgentState::Done, Some("3"), "3")], false)
            .remove(0);
        assert_eq!(
            watch.offer(notice(&probe, done("t1"))),
            Offered::Joined { opened: true }
        );
        assert_eq!(
            watch.offer(notice(&probe, done("t1"))),
            Offered::Quiet,
            "the same turn is told once"
        );
        let qa = Probe {
            agent_id: "qa".into(),
            agent_name: "QA".into(),
            session_id: "q".into(),
            waiting: false,
        };
        assert_eq!(
            watch.offer(notice(&qa, done("t9"))),
            Offered::Joined { opened: false }
        );
        let question = RoomNotice::Question {
            request_id: "r".into(),
            text: "Qual?".into(),
        };
        let asked = Probe {
            waiting: true,
            ..qa.clone()
        };
        assert!(
            matches!(watch.offer(notice(&asked, question)), Offered::Now(_)),
            "a request is never held nor joined"
        );
        let batch = watch.close_batch();
        assert_eq!(batch.len(), 2);
        assert!(watch.close_batch().is_empty());
    }
}
