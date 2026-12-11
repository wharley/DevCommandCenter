//! What a person set under an agent's "Enviar sem perguntar" that will not
//! do what they expect, said before the first real case shows it: a choice
//! whose trigger is off, a grant that holds nowhere. Pure, with no model:
//! the desktop's "Conferir" and the team's state an agent reads
//! (`dcc_team_state`) say the same things from the same rules.

use serde_json::Value;

use super::agent_trigger::Trigger;

/// One agent's grants and switches, as the check needs them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grants {
    /// "Pausar todos".
    pub paused: bool,
    /// Its reviews go by themselves (comment or decide).
    pub review: bool,
    pub review_projects: Vec<String>,
    pub deliver: bool,
    pub deliver_projects: Vec<String>,
    pub fix_in_task: bool,
    /// The triggers turned on for it.
    pub triggers: Vec<Trigger>,
}

impl Grants {
    /// Whether anything goes without asking.
    pub fn any(&self) -> bool {
        self.review || self.deliver || self.fix_in_task
    }
}

/// Something set that does not close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    /// "Pausar todos" is on: nothing goes by itself.
    Paused,
    /// "Corrigir na tarefa" is picked but "review received" is off.
    FixWithoutTrigger,
    /// A review grant with nothing that starts a review.
    ReviewNeverStarts,
    /// A grant picked with no project: it holds nowhere.
    HoldsNowhere,
}

impl Gap {
    /// `agents.autoSend.check.<key>`
    pub fn key(self) -> &'static str {
        match self {
            Self::Paused => "paused",
            Self::FixWithoutTrigger => "fixWithoutTrigger",
            Self::ReviewNeverStarts => "reviewNeverStarts",
            Self::HoldsNowhere => "holdsNowhere",
        }
    }

    /// The gap as an agent reads it.
    pub fn says(self) -> &'static str {
        match self {
            Self::Paused => "\"Pausar todos\" is on: nothing goes by itself until the person turns it off.",
            Self::FixWithoutTrigger => "\"Corrigir na tarefa\" is picked, but its \"review received\" trigger is off: nothing starts it.",
            Self::ReviewNeverStarts => "Its reviews go without asking, but no trigger starts a review.",
            Self::HoldsNowhere => "Something is granted with no project picked: it holds nowhere.",
        }
    }
}

/// What does not close in `grants`.
pub fn gaps(grants: &Grants) -> Vec<Gap> {
    let mut gaps = Vec::new();
    if grants.any() && grants.paused {
        gaps.push(Gap::Paused);
    }
    let on = |trigger| grants.triggers.contains(&trigger);
    if grants.fix_in_task && !on(Trigger::ReviewReceived) {
        gaps.push(Gap::FixWithoutTrigger);
    }
    if grants.review
        && !grants.review_projects.is_empty()
        && !on(Trigger::ReviewRequested)
        && !on(Trigger::PrUpdated)
    {
        gaps.push(Gap::ReviewNeverStarts);
    }
    if (grants.review && grants.review_projects.is_empty())
        || (grants.deliver && grants.deliver_projects.is_empty())
    {
        gaps.push(Gap::HoldsNowhere);
    }
    gaps
}

/// `agent_id`'s grants as the desktop's file keeps them
/// (`agent-triggers.json`); what the file does not say is off.
pub fn stored_grants(file: &Value, agent_id: &str) -> Grants {
    let own = &file["autoSend"][agent_id];
    let list = |value: &Value| -> Vec<String> {
        value
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    let triggers = file["on"][agent_id]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| serde_json::from_value::<Trigger>(item.clone()).ok())
                .collect()
        })
        .unwrap_or_default();
    Grants {
        paused: file["paused"].as_bool().unwrap_or(false),
        review: matches!(own["review"].as_str(), Some("comment" | "decide")),
        review_projects: list(&own["reviewProjects"]),
        deliver: own["deliver"].as_bool().unwrap_or(false),
        deliver_projects: list(&own["deliverProjects"]),
        fix_in_task: own["fixInTask"].as_bool().unwrap_or(false),
        triggers,
    }
}

/// How far `agent_id`'s reviews go by themselves, as stored: "ask" when
/// the file does not say.
pub fn stored_review_send(file: &Value, agent_id: &str) -> String {
    file["autoSend"][agent_id]["review"]
        .as_str()
        .unwrap_or("ask")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_stored_file_reads_into_the_grants_the_check_uses() {
        let file = json!({
            "paused": false,
            "on": {"rev": ["reviewRequested", "reviewReceived", "somethingNewer"]},
            "autoSend": {
                "rev": {"review": "decide", "reviewProjects": ["app"], "fixInTask": true},
                "dev": {"deliver": true, "deliverProjects": []},
            }
        });
        let rev = stored_grants(&file, "rev");
        assert!(rev.review && rev.fix_in_task && rev.any());
        assert_eq!(
            rev.triggers,
            [Trigger::ReviewRequested, Trigger::ReviewReceived]
        );
        assert!(gaps(&rev).is_empty());
        // Delivery granted with no project picked.
        assert_eq!(gaps(&stored_grants(&file, "dev")), [Gap::HoldsNowhere]);
        // An agent the file does not know has nothing granted.
        let none = stored_grants(&file, "other");
        assert!(!none.any() && gaps(&none).is_empty());
        assert!(!stored_grants(&json!(null), "rev").any());
    }
}
