//! The "Histórico" tab's lanes: each commit sits on a lane, lanes carry the
//! commit they wait for down the list, a merge's other parents open lanes of
//! their own, and lanes that wait for the same commit meet at it. Built a
//! page at a time from where the last page stopped (`GraphBuilder`), so a
//! new page never redraws the ones before.

use dcc_core::domain::git_history::LogCommit;

/// A lane's color: the task's own line and its base are fixed, the rest
/// take turns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneColor {
    Task,
    Base,
    Other(u8),
}

/// How many colors the other lanes take turns with.
const OTHERS: u8 = 4;

/// One row's drawing: lanes are columns, the row's top half comes from the
/// row above and its bottom half goes to the row below.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphRow {
    pub node: usize,
    pub color: LaneColor,
    /// Lanes passing by, top to bottom.
    pub through: Vec<(usize, LaneColor)>,
    /// From a lane's top into the node (its own lane, or lanes meeting).
    pub incoming: Vec<(usize, LaneColor)>,
    /// From the node down to a lane (the first parent, then merge parents).
    pub outgoing: Vec<(usize, LaneColor)>,
    /// Lanes this row spans.
    pub width: usize,
}

#[derive(Clone, Debug, Default)]
pub struct GraphBuilder {
    /// What each lane waits for, and its color.
    lanes: Vec<Option<(String, LaneColor)>>,
    turn: u8,
    head: Option<String>,
    base: Option<String>,
}

impl GraphBuilder {
    /// `head` is the task's commit, `base` its base branch's name.
    pub fn new(head: Option<String>, base: Option<String>) -> Self {
        Self {
            head,
            base,
            ..Self::default()
        }
    }

    /// The uncommitted changes' row, on the task's lane above its commit.
    pub fn uncommitted(&mut self) -> Option<GraphRow> {
        let head = self.head.clone()?;
        let lane = self.place(None);
        self.lanes[lane] = Some((head, LaneColor::Task));
        Some(GraphRow {
            node: lane,
            color: LaneColor::Task,
            through: self.passing(lane),
            incoming: Vec::new(),
            outgoing: vec![(lane, LaneColor::Task)],
            width: self.lanes.len(),
        })
    }

    pub fn push(&mut self, commit: &LogCommit) -> GraphRow {
        let waiting: Vec<usize> = self
            .lanes
            .iter()
            .enumerate()
            .filter(|(_, lane)| lane.as_ref().is_some_and(|(sha, _)| *sha == commit.sha))
            .map(|(index, _)| index)
            .collect();
        let (node, color) = match waiting.first() {
            Some(&lane) => (lane, self.lanes[lane].as_ref().map(|l| l.1).unwrap()),
            None => {
                let color = self.color_for(commit);
                (self.place(None), color)
            }
        };
        let incoming: Vec<(usize, LaneColor)> = waiting
            .iter()
            .map(|&lane| (lane, self.lanes[lane].as_ref().map(|l| l.1).unwrap()))
            .collect();
        let width_before = self.lanes.len();
        for &lane in &waiting {
            self.lanes[lane] = None;
        }
        let through = self.passing_except(&waiting);
        let mut outgoing = Vec::new();
        if let Some(first) = commit.parents.first() {
            self.grow(node);
            match self.waiting_for(first) {
                // Another lane already waits for it: this one ends there.
                Some((lane, lane_color)) if lane != node => outgoing.push((lane, lane_color)),
                _ => {
                    self.lanes[node] = Some((first.clone(), color));
                    outgoing.push((node, color));
                }
            }
        }
        for parent in commit.parents.iter().skip(1) {
            match self.waiting_for(parent) {
                Some(found) => outgoing.push(found),
                None => {
                    let other = self.next_other();
                    let lane = self.place(Some(node));
                    self.lanes[lane] = Some((parent.clone(), other));
                    outgoing.push((lane, other));
                }
            }
        }
        while self.lanes.last().is_some_and(Option::is_none) {
            self.lanes.pop();
        }
        GraphRow {
            node,
            color,
            through,
            incoming,
            outgoing,
            width: width_before.max(self.lanes.len()).max(node + 1),
        }
    }

    fn color_for(&mut self, commit: &LogCommit) -> LaneColor {
        if self.head.as_deref() == Some(commit.sha.as_str()) {
            return LaneColor::Task;
        }
        let base = self.base.as_deref();
        let on_base = base.is_some_and(|base| {
            commit
                .refs
                .iter()
                .any(|r| r.name == base || r.name.strip_prefix("origin/") == Some(base))
        });
        if on_base {
            LaneColor::Base
        } else {
            self.next_other()
        }
    }

    fn next_other(&mut self) -> LaneColor {
        let color = LaneColor::Other(self.turn % OTHERS);
        self.turn = self.turn.wrapping_add(1);
        color
    }

    /// A free lane (right of `after`, for a merge's parent), else a new one.
    fn place(&mut self, after: Option<usize>) -> usize {
        let from = after.map_or(0, |lane| lane + 1);
        if let Some(free) = (from..self.lanes.len()).find(|&lane| self.lanes[lane].is_none()) {
            return free;
        }
        self.lanes.push(None);
        self.lanes.len() - 1
    }

    fn grow(&mut self, lane: usize) {
        while self.lanes.len() <= lane {
            self.lanes.push(None);
        }
    }

    fn waiting_for(&self, sha: &str) -> Option<(usize, LaneColor)> {
        self.lanes.iter().enumerate().find_map(|(index, lane)| {
            lane.as_ref()
                .filter(|(waits, _)| waits == sha)
                .map(|(_, color)| (index, *color))
        })
    }

    fn passing(&self, except: usize) -> Vec<(usize, LaneColor)> {
        self.passing_except(&[except])
    }

    fn passing_except(&self, except: &[usize]) -> Vec<(usize, LaneColor)> {
        self.lanes
            .iter()
            .enumerate()
            .filter(|(index, _)| !except.contains(index))
            .filter_map(|(index, lane)| lane.as_ref().map(|(_, color)| (index, *color)))
            .collect()
    }
}

/// A row with no lines: a search or one file's history.
pub fn flat_row() -> GraphRow {
    GraphRow {
        node: 0,
        color: LaneColor::Task,
        through: Vec::new(),
        incoming: Vec::new(),
        outgoing: Vec::new(),
        width: 1,
    }
}

#[cfg(test)]
mod tests {
    use dcc_core::domain::git_history::{GitRef, GitRefKind};

    use super::*;

    fn commit(sha: &str, parents: &[&str]) -> LogCommit {
        LogCommit {
            sha: sha.into(),
            parents: parents.iter().map(|p| p.to_string()).collect(),
            author: String::new(),
            email: String::new(),
            at: 0,
            subject: String::new(),
            refs: Vec::new(),
        }
    }

    #[test]
    fn a_straight_line_stays_on_one_lane() {
        let mut graph = GraphBuilder::new(Some("c".into()), None);
        let rows: Vec<GraphRow> = [commit("c", &["b"]), commit("b", &["a"]), commit("a", &[])]
            .iter()
            .map(|c| graph.push(c))
            .collect();
        assert!(rows.iter().all(|row| row.node == 0 && row.width == 1));
        assert_eq!(rows[0].color, LaneColor::Task);
        assert!(rows[0].incoming.is_empty(), "the tip starts the line");
        assert_eq!(rows[1].incoming, [(0, LaneColor::Task)]);
        assert!(rows[2].outgoing.is_empty(), "the root ends it");
    }

    #[test]
    fn a_merge_opens_a_lane_and_the_lanes_meet_again() {
        // m merges f into the line; f and b both come from a.
        let mut base_tip = commit("m", &["b", "f"]);
        base_tip.refs = vec![GitRef {
            name: "main".into(),
            kind: GitRefKind::Branch,
        }];
        let mut graph = GraphBuilder::new(None, Some("main".into()));
        let merge = graph.push(&base_tip);
        assert_eq!(merge.color, LaneColor::Base);
        assert_eq!(merge.outgoing.len(), 2);
        assert_eq!(
            merge.outgoing[1].0, 1,
            "the merged side on a lane of its own"
        );
        let b = graph.push(&commit("b", &["a"]));
        assert_eq!((b.node, b.through.len()), (0, 1), "the side lane passes by");
        let f = graph.push(&commit("f", &["a"]));
        assert_eq!(f.node, 1);
        assert_eq!(
            f.outgoing,
            [(0, LaneColor::Base)],
            "f joins the lane waiting for a"
        );
        let a = graph.push(&commit("a", &[]));
        assert_eq!(a.node, 0);
        assert_eq!(a.width, 1, "the side lane closed");
    }

    #[test]
    fn the_uncommitted_row_sits_on_the_task_lane_even_below_newer_work() {
        let mut graph = GraphBuilder::new(Some("h".into()), None);
        let wip = graph.uncommitted().unwrap();
        assert_eq!((wip.node, wip.color), (0, LaneColor::Task));
        // An upstream commit newer than HEAD comes first in the list.
        let upstream = graph.push(&commit("u", &["h"]));
        assert_eq!(upstream.node, 1);
        assert_eq!(
            upstream.outgoing,
            [(0, LaneColor::Task)],
            "it bends into the lane already waiting for HEAD"
        );
        let head = graph.push(&commit("h", &["p"]));
        assert_eq!(head.node, 0);
        assert_eq!(head.color, LaneColor::Task);
        assert_eq!(head.incoming, [(0, LaneColor::Task)]);
    }

    #[test]
    fn a_second_page_goes_on_from_where_the_first_stopped() {
        let commits = [
            commit("d", &["c"]),
            commit("c", &["b", "x"]),
            commit("x", &["a"]),
            commit("b", &["a"]),
            commit("a", &[]),
        ];
        let mut whole = GraphBuilder::new(Some("d".into()), None);
        let all: Vec<GraphRow> = commits.iter().map(|c| whole.push(c)).collect();
        let mut paged = GraphBuilder::new(Some("d".into()), None);
        let mut rows: Vec<GraphRow> = commits[..2].iter().map(|c| paged.push(c)).collect();
        rows.extend(commits[2..].iter().map(|c| paged.push(c)));
        assert_eq!(rows, all);
    }
}
