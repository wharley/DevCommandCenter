//! What the team's conversation is made of, as data: its lines in time
//! order (`room_timeline`), with the days between them (`room_flow`). What
//! DCC itself has for the person sits above them (`room_away`). Read again only when the room's data moves
//! (`room_list`); each row is drawn when it shows (`room_items`).

use dcc_core::domain::agent_routine::is_quiet;
use gpui::Context;

use std::rc::Rc;

use super::room::TeamRoom;
use super::room_said::Said;
use super::room_steps::StepsRow;
use crate::data::agent_mentions::MentionNames;
use crate::data::agents::AgentRecord;
use crate::data::team_room::{RoomLine, Speaker};

/// What the rows were built for: the agent shown alone, if one is.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Scope {
    pub focus: Option<String>,
}

/// One row of the conversation. `index` is its place among the lines, as
/// the tests know it (`room-said-3`).
#[derive(Clone, Debug)]
pub(crate) enum Row {
    /// A line; `first` when an answer opens a group (face, name and time),
    /// `said` the person's message split once (`room_flow`, `room_said`).
    Line {
        index: usize,
        line: RoomLine,
        first: bool,
        said: Option<Rc<Said>>,
        /// The folded line of the turn's work, open or not (`room_steps`).
        steps: Option<Rc<StepsRow>>,
    },
    /// Where the local day changes (`room_flow`).
    Day { day: chrono::NaiveDate },
}

impl Row {
    /// Whether `other` draws the same, wherever it sits: a row that moved
    /// down keeps its height.
    pub(crate) fn same(&self, other: &Row) -> bool {
        match (self, other) {
            (
                Row::Line {
                    line: a,
                    first: fa,
                    said: sa,
                    steps: ta,
                    ..
                },
                Row::Line {
                    line: b,
                    first: fb,
                    said: sb,
                    steps: tb,
                    ..
                },
            ) => a == b && fa == fb && sa == sb && ta == tb,
            (Row::Day { day: a }, Row::Day { day: b }) => a == b,
            _ => false,
        }
    }
}

#[derive(Default)]
pub(crate) struct RoomModel {
    pub scope: Scope,
    pub agents: Vec<AgentRecord>,
    /// The team's names, for the mentions in what is drawn.
    pub mentions: Rc<MentionNames>,
    pub rows: Vec<Row>,
    /// The person's and the agents' lines, for "3 novas" (`room_jump`).
    pub talk: usize,
    /// The last answer that reports each task, by the task's id: a task's
    /// report is where it stands now, so it shows once, under that answer,
    /// not again under every earlier one (`room_report`).
    pub reports: std::collections::HashMap<String, String>,
}

impl RoomModel {
    pub(crate) fn agent(&self, id: &str) -> Option<&AgentRecord> {
        self.agents.iter().find(|agent| agent.id == id)
    }

    /// The answers' lines, for the markdown kept by line.
    pub(crate) fn answers(&self) -> impl Iterator<Item = (&str, &str)> {
        self.rows.iter().filter_map(|row| match row {
            Row::Line { line, .. } if line.speaker == Speaker::Agent => {
                Some((line.key.as_str(), line.text.as_str()))
            }
            _ => None,
        })
    }
}

impl TeamRoom {
    pub(crate) fn scope(&self) -> Scope {
        Scope {
            focus: self.focus.clone(),
        }
    }

    /// The room's rows now.
    pub(super) fn build_rows(&self, cx: &mut Context<Self>) -> RoomModel {
        let agents: Vec<AgentRecord> = self.sidebar.read(cx).agents().to_vec();
        let mut lines: Vec<Option<RoomLine>> = self
            .lines()
            .into_iter()
            .filter(|line| self.shows(&line.agent_id))
            .map(|line| Some(line.clone()))
            .collect();
        let timeline =
            super::room_timeline::order(lines.iter().flatten().map(|line| line.at.as_str()));
        let mentions = Rc::new(MentionNames::new(
            agents
                .iter()
                .map(|agent| (agent.name.as_str(), agent.avatar.color.as_str())),
            crate::agent::avatar_rgb,
        ));
        let known = |id: &str| agents.iter().any(|agent| agent.id == id);
        let mut rows = Vec::with_capacity(timeline.len());
        for index in timeline {
            let Some(line) = lines[index].take() else {
                continue;
            };
            // A routine with nothing to report stays quiet.
            let quiet = line.speaker == Speaker::Agent && is_quiet(&line.text);
            if known(&line.agent_id) && !quiet {
                let said = super::room_said::is_message(&line)
                    .then(|| Rc::new(Said::new(&line.text, &mentions)));
                let steps = (line.speaker == Speaker::Agent)
                    .then(|| self.steps_row(&line, cx))
                    .flatten();
                rows.push(Row::Line {
                    index,
                    line,
                    first: true,
                    said,
                    steps,
                });
            }
        }
        let rows = super::room_flow::arrange(rows);
        let talk = super::room_jump::talk(&rows);
        let mut model = RoomModel {
            scope: self.scope(),
            agents,
            mentions,
            rows,
            talk,
            reports: Default::default(),
        };
        // Later lines win: the rows are in the order they show.
        let mut reports = std::collections::HashMap::new();
        for row in &model.rows {
            if let Row::Line { line, .. } = row {
                for task in &line.tasks {
                    reports.insert(task.clone(), line.key.clone());
                }
            }
        }
        model.reports = reports;
        model
    }
}
