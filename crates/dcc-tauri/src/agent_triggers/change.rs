//! A change the person makes to what wakes an agent, as one value: the app
//! applies it to its own file, or sends it to the computer the agent lives
//! on, which applies the same (`POST /api/v1/agents/:id/triggers`). And the
//! whole state as it travels with that computer's team, read only there.

use dcc_core::domain::agent_change::Change;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{apply_grants, AgentTriggers, QuietHours, ReviewSend, Trigger};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TriggerChange {
    Switch {
        trigger: Trigger,
        on: bool,
    },
    /// "Teto por dia"; none: no ceiling.
    Ceiling {
        daily: Option<usize>,
    },
    /// The quiet hours, the whole team's.
    Quiet {
        hours: Option<QuietHours>,
    },
    /// "Retomar": the brake starts over.
    Attend,
    /// "Pausar agentes" and "Retomar agentes", the whole team's.
    Pause {
        on: bool,
    },
    /// "Passar": another computer's Reviewer takes these repositories
    /// (`over`), or this one takes them back.
    #[serde(rename_all = "camelCase")]
    HandOver {
        trigger: Trigger,
        /// `owner/name`
        repositories: Vec<String>,
        over: bool,
    },
    /// "Enviar sem perguntar": what it may send of a review.
    ReviewSend {
        send: ReviewSend,
    },
    /// A project that holds in.
    #[serde(rename_all = "camelCase")]
    ReviewSendIn {
        project_id: String,
        on: bool,
    },
    /// Whether a task it opened is sent by itself.
    Deliver {
        on: bool,
    },
    #[serde(rename_all = "camelCase")]
    DeliverIn {
        project_id: String,
        on: bool,
    },
    /// "Ao abrir o PR".
    DeliverNote {
        note: String,
    },
    /// Whether review comments go straight to the task to be fixed.
    FixInTask {
        on: bool,
    },
    /// "Aplicar" on what the agent would do without asking.
    Grant {
        change: Change,
    },
}

impl AgentTriggers {
    pub fn apply(&mut self, agent_id: &str, change: TriggerChange) {
        match change {
            TriggerChange::Switch { trigger, on } => self.set(agent_id, trigger, on),
            TriggerChange::Ceiling { daily } => self.set_daily_ceiling(agent_id, daily),
            TriggerChange::Quiet { hours } => self.set_quiet(hours),
            TriggerChange::Attend => self.attend(agent_id, chrono::Utc::now()),
            TriggerChange::Pause { on } => self.set_paused(on),
            TriggerChange::HandOver {
                trigger,
                repositories,
                over,
            } => self.set_handed_over(agent_id, trigger, &repositories, over),
            TriggerChange::ReviewSend { send } => self.set_review_send(agent_id, send),
            TriggerChange::ReviewSendIn { project_id, on } => {
                self.set_review_send_in(agent_id, &project_id, on)
            }
            TriggerChange::Deliver { on } => self.set_deliver(agent_id, on),
            TriggerChange::DeliverIn { project_id, on } => {
                self.set_deliver_in(agent_id, &project_id, on)
            }
            TriggerChange::DeliverNote { note } => self.set_deliver_note(agent_id, &note),
            TriggerChange::FixInTask { on } => self.set_fix_in_task(agent_id, on),
            TriggerChange::Grant { change } if change.about() == agent_id => {
                apply_grants(&change, self)
            }
            // Never another agent's than the one named.
            TriggerChange::Grant { .. } => {}
        }
    }

    /// The state as another computer reads it.
    pub fn to_value(&self) -> Value {
        serde_json::to_value(&self.stored).unwrap_or_default()
    }

    /// Another computer's state: a copy that keeps nothing on disk.
    pub fn from_value(value: Value) -> Self {
        Self {
            stored: serde_json::from_value(value).unwrap_or_default(),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::agent_change::TriggerSwitch;

    fn grant(agent: &str) -> Change {
        Change::Grants {
            agent_id: agent.into(),
            review: None,
            review_projects: None,
            deliver: None,
            deliver_projects: None,
            fix_in_task: None,
            triggers: vec![TriggerSwitch {
                trigger: Trigger::ReviewReceived,
                before: false,
                after: true,
            }],
        }
    }

    #[test]
    fn a_change_and_the_state_travel_whole() {
        let mut there = AgentTriggers::default();
        for change in [
            TriggerChange::Switch {
                trigger: Trigger::CiFailed,
                on: true,
            },
            TriggerChange::Ceiling { daily: None },
            TriggerChange::Quiet {
                hours: Some(QuietHours { from: 22, to: 8 }),
            },
            TriggerChange::ReviewSend {
                send: ReviewSend::Decide,
            },
            TriggerChange::ReviewSendIn {
                project_id: "p-1".into(),
                on: true,
            },
            TriggerChange::Deliver { on: true },
            TriggerChange::DeliverIn {
                project_id: "p-1".into(),
                on: true,
            },
            TriggerChange::DeliverNote {
                note: "avise".into(),
            },
            TriggerChange::FixInTask { on: true },
            TriggerChange::Pause { on: true },
            TriggerChange::Grant {
                change: grant("rev"),
            },
            // One named for somebody else changes nobody.
            TriggerChange::Grant {
                change: grant("dev"),
            },
        ] {
            let sent = serde_json::to_string(&change).unwrap();
            there.apply("rev", serde_json::from_str(&sent).unwrap());
        }
        let here = AgentTriggers::from_value(there.to_value());
        assert!(here.is_on("rev", Trigger::CiFailed));
        assert_eq!(here.daily_ceiling("rev"), None);
        assert!(here.paused());
        assert_eq!(here.review_send_choice("rev"), ReviewSend::Decide);
        assert!(here.review_send_in("rev", "p-1") && !here.review_send_in("rev", "p-2"));
        assert!(here.deliver_on("rev") && here.deliver_in("rev", "p-1"));
        assert_eq!(here.deliver_note("rev"), "avise");
        assert!(here.fix_in_task_choice("rev"));
        assert!(here.is_on("rev", Trigger::ReviewReceived));
        assert!(!here.any_on("dev"));
        assert_eq!(here.quiet(), Some(QuietHours { from: 22, to: 8 }));
        // Nothing read: nothing on.
        assert!(!AgentTriggers::from_value(Value::Null).any_on("rev"));
    }
}
