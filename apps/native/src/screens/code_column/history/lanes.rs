//! A "Histórico" row's lanes, painted: lines from the row above into the
//! node, from the node down to the row below, lanes passing by, and the
//! node itself (a ring for the task's commit, dashed for the uncommitted
//! changes).

use gpui::{
    BorderStyle, Bounds, Hsla, PathBuilder, Pixels, Point, Window, canvas, div, point, prelude::*,
    px, quad, size,
};

use crate::data::git_graph::{GraphRow, LaneColor};
use crate::theme::Appearance;
use crate::theme::color::{hex, oklch};

/// A row's height: subject and refs above, author · when · hash below.
pub(super) const ROW_HEIGHT: f32 = 44.0;
const FIRST_X: f32 = 12.0;
const STEP: f32 = 15.0;
/// More lanes than this are drawn squeezed, not wider: the column is 380px.
const MAX_LANES: usize = 6;
const STROKE: f32 = 2.0;

/// The graph's width for rows that span `lanes` lanes.
pub(super) fn graph_width(lanes: usize) -> f32 {
    (FIRST_X * 2.0 + STEP * (lanes.clamp(1, MAX_LANES) as f32 - 1.0)).max(32.0)
}

fn lane_x(lane: usize, lanes: usize) -> f32 {
    let step = if lanes > MAX_LANES {
        STEP * (MAX_LANES as f32 - 1.0) / (lanes as f32 - 1.0)
    } else {
        STEP
    };
    FIRST_X + step * lane as f32
}

/// The task's line is violet, its base the app's calm accent, the rest take
/// turns through amber, blue, rose and cyan.
pub(crate) fn lane_color(color: LaneColor, appearance: Appearance, calm: Hsla) -> Hsla {
    let dark = appearance == Appearance::Dark;
    match color {
        LaneColor::Task if dark => oklch(0.72, 0.16, 290.0),
        LaneColor::Task => oklch(0.55, 0.2, 290.0),
        LaneColor::Base => calm,
        LaneColor::Other(turn) => match (turn % 4, dark) {
            (0, true) => hex(0xe8b65e),
            (0, false) => hex(0xac751c),
            (1, true) => oklch(0.75, 0.12, 250.0),
            (1, false) => oklch(0.55, 0.15, 250.0),
            (2, true) => oklch(0.74, 0.13, 12.0),
            (2, false) => oklch(0.56, 0.17, 12.0),
            (_, true) => oklch(0.78, 0.1, 200.0),
            (_, false) => oklch(0.55, 0.11, 200.0),
        },
    }
}

/// How the node is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Node {
    Commit,
    /// The task's own commit (HEAD): a ring with a dot.
    Head,
    /// "Mudanças não commitadas".
    Uncommitted,
}

#[derive(Clone)]
pub(super) struct Lanes {
    pub row: GraphRow,
    pub node: Node,
    /// The lanes the whole list spans, so every row lines up.
    pub lanes: usize,
    pub appearance: Appearance,
    pub calm: Hsla,
    /// The column's background, behind the node's ring.
    pub background: Hsla,
}

impl Lanes {
    fn color(&self, color: LaneColor) -> Hsla {
        lane_color(color, self.appearance, self.calm)
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let origin = bounds.origin;
        let at = |lane: usize, y: f32| -> Point<Pixels> {
            point(origin.x + px(lane_x(lane, self.lanes)), origin.y + px(y))
        };
        let mid = ROW_HEIGHT / 2.0;
        let dashed = self.node == Node::Uncommitted;
        let stroke = |window: &mut Window, color: Hsla, draw: &dyn Fn(&mut PathBuilder)| {
            let mut path = PathBuilder::stroke(px(STROKE));
            if dashed {
                path = path.dash_array(&[px(3.0), px(3.0)]);
            }
            draw(&mut path);
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        };
        for &(lane, color) in &self.row.through {
            stroke(window, self.color(color), &|path| {
                path.move_to(at(lane, 0.0));
                path.line_to(at(lane, ROW_HEIGHT));
            });
        }
        let node = self.row.node;
        for &(lane, color) in &self.row.incoming {
            stroke(window, self.color(color), &|path| {
                path.move_to(at(lane, 0.0));
                if lane == node {
                    path.line_to(at(node, mid));
                } else {
                    // A lane bends into the node it was waiting for.
                    path.line_to(at(lane, mid - 10.0));
                    path.curve_to(at(node, mid), at(lane, mid));
                }
            });
        }
        for &(lane, color) in &self.row.outgoing {
            stroke(window, self.color(color), &|path| {
                path.move_to(at(node, mid));
                if lane == node {
                    path.line_to(at(lane, ROW_HEIGHT));
                } else {
                    // A merge's other parent leaves for its own lane.
                    path.curve_to(at(lane, mid + 10.0), at(lane, mid));
                    path.line_to(at(lane, ROW_HEIGHT));
                }
            });
        }
        let color = self.color(self.row.color);
        let center = at(node, mid);
        let circle = |radius: f32| {
            Bounds::new(
                point(center.x - px(radius), center.y - px(radius)),
                size(px(radius * 2.0), px(radius * 2.0)),
            )
        };
        match self.node {
            Node::Uncommitted => window.paint_quad(quad(
                circle(4.5),
                px(4.5),
                self.background,
                px(STROKE),
                color,
                BorderStyle::Dashed,
            )),
            Node::Head => {
                window.paint_quad(quad(
                    circle(6.0),
                    px(6.0),
                    self.background,
                    px(STROKE),
                    color,
                    BorderStyle::Solid,
                ));
                window.paint_quad(quad(
                    circle(2.5),
                    px(2.5),
                    color,
                    px(0.0),
                    color,
                    BorderStyle::Solid,
                ));
            }
            Node::Commit => window.paint_quad(quad(
                circle(4.75),
                px(4.75),
                color,
                px(1.5),
                self.background,
                BorderStyle::Solid,
            )),
        }
    }
}

/// The row's graph, `graph_width` wide.
pub(super) fn lanes(lanes: Lanes) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .w(px(graph_width(lanes.lanes)))
        .h(px(ROW_HEIGHT))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| lanes.paint(bounds, window),
            )
            .size_full(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_lanes_squeeze_into_the_widest_graph() {
        assert_eq!(graph_width(1), 32.0);
        assert_eq!(graph_width(3), 54.0);
        assert_eq!(graph_width(20), graph_width(MAX_LANES));
        let last = lane_x(19, 20);
        assert!((last - lane_x(MAX_LANES - 1, MAX_LANES)).abs() < 0.01);
    }
}
