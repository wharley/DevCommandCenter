//! What is drawn on an image before it goes: arrows, boxes, numbered
//! badges and text labels, in the image's own pixels so the flattened copy
//! matches what the editor showed (T3's `ImageAnnotationOverlay`). One
//! color, a white halo under every mark so it reads on any screenshot.

/// A point in image pixels.
pub type At = (f32, f32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Arrow,
    Box,
    Number,
    Text,
}

impl Tool {
    pub const ALL: [Tool; 4] = [Tool::Arrow, Tool::Box, Tool::Number, Tool::Text];

    /// The key that picks it (A, B, N, T).
    pub fn key(self) -> &'static str {
        match self {
            Tool::Arrow => "a",
            Tool::Box => "b",
            Tool::Number => "n",
            Tool::Text => "t",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Tool::Arrow => "arrow-up-right",
            Tool::Box => "square",
            Tool::Number => "hash",
            Tool::Text => "type",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Tool::Arrow => "annotate.tool.arrow",
            Tool::Box => "annotate.tool.box",
            Tool::Number => "annotate.tool.number",
            Tool::Text => "annotate.tool.text",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Arrow { from: At, to: At },
    Box { from: At, to: At },
    Number { at: At, n: usize },
    Text { at: At, text: String },
}

/// Sizes in image pixels: the editor's screen sizes times how many image
/// pixels one screen pixel shows (`unit`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    pub stroke: f32,
    pub halo: f32,
    pub radius: f32,
    pub badge: f32,
    pub number_font: f32,
    pub text_font: f32,
}

impl Sizes {
    pub fn at(unit: f32) -> Self {
        Self {
            stroke: 3.5 * unit,
            halo: 7.0 * unit,
            radius: 6.0 * unit,
            badge: 13.0 * unit,
            number_font: 13.0 * unit,
            text_font: 16.0 * unit,
        }
    }
}

/// The shortest drag that counts as a mark, in screen pixels.
pub const MIN_DRAG: f32 = 6.0;

/// The arrow's head: left wing, tip, right wing; none for a stroke shorter
/// than its width.
pub fn arrow_head(from: At, to: At, stroke: f32) -> Option<[At; 3]> {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let length = dx.hypot(dy);
    if length < stroke {
        return None;
    }
    let angle = dy.atan2(dx);
    let head = (stroke * 4.5).min(length * 0.65);
    let wing = |turn: f32| {
        (
            to.0 - head * (angle + turn).cos(),
            to.1 - head * (angle + turn).sin(),
        )
    };
    let spread = std::f32::consts::PI / 7.0;
    Some([wing(-spread), to, wing(spread)])
}

/// The box's corners as left, top, width, height.
pub fn rect(from: At, to: At) -> (f32, f32, f32, f32) {
    (
        from.0.min(to.0),
        from.1.min(to.1),
        (to.0 - from.0).abs(),
        (to.1 - from.1).abs(),
    )
}

/// The next badge's number: one more than the highest drawn.
pub fn next_number(marks: &[Mark]) -> usize {
    marks
        .iter()
        .filter_map(|mark| match mark {
            Mark::Number { n, .. } => Some(*n),
            _ => None,
        })
        .max()
        .unwrap_or(0)
        + 1
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The marks as an SVG the size of the image (`color` and `on_color` as
/// `#rrggbb`), transparent where nothing is drawn.
pub fn svg(marks: &[Mark], size: (u32, u32), sizes: Sizes, color: &str, on_color: &str) -> String {
    let mut body = String::new();
    let line = |d: &str, width: f32, stroke: &str| {
        format!(
            "<path d=\"{d}\" fill=\"none\" stroke=\"{stroke}\" stroke-width=\"{width}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>"
        )
    };
    for mark in marks {
        match mark {
            Mark::Arrow { from, to } => {
                let mut d = format!("M{} {} L{} {}", from.0, from.1, to.0, to.1);
                if let Some([left, tip, right]) = arrow_head(*from, *to, sizes.stroke) {
                    d.push_str(&format!(
                        " M{} {} L{} {} L{} {}",
                        left.0, left.1, tip.0, tip.1, right.0, right.1
                    ));
                }
                body.push_str(&line(&d, sizes.halo, "#ffffff"));
                body.push_str(&line(&d, sizes.stroke, color));
            }
            Mark::Box { from, to } => {
                let (x, y, w, h) = rect(*from, *to);
                for (width, stroke) in [(sizes.halo, "#ffffff"), (sizes.stroke, color)] {
                    body.push_str(&format!(
                        "<rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" rx=\"{r}\" fill=\"none\" stroke=\"{stroke}\" stroke-width=\"{width}\" stroke-linejoin=\"round\"/>",
                        r = sizes.radius
                    ));
                }
            }
            Mark::Number { at, n } => {
                body.push_str(&format!(
                    "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{color}\" stroke=\"#ffffff\" stroke-width=\"{}\"/>",
                    at.0,
                    at.1,
                    sizes.badge,
                    sizes.halo * 0.36
                ));
                body.push_str(&format!(
                    "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"Geist\" font-weight=\"700\" font-size=\"{}\" fill=\"{on_color}\">{n}</text>",
                    at.0,
                    at.1 + sizes.number_font * 0.36,
                    sizes.number_font
                ));
            }
            Mark::Text { at, text } => {
                body.push_str(&format!(
                    "<text x=\"{}\" y=\"{}\" font-family=\"Geist\" font-weight=\"700\" font-size=\"{}\" fill=\"{color}\" stroke=\"#ffffff\" stroke-width=\"{}\" stroke-linejoin=\"round\" paint-order=\"stroke\">{}</text>",
                    at.0,
                    at.1 + sizes.text_font * 0.8,
                    sizes.text_font,
                    sizes.halo * 0.55,
                    escape(text)
                ));
            }
        }
    }
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">{body}</svg>",
        w = size.0,
        h = size.1
    )
}

/// What the badges say, as the list that goes into the request: every
/// number in order, its note after it (a number without one stays for the
/// person to fill in). Nothing when no badge was placed.
pub fn notes_list(heading: &str, notes: &[(usize, String)]) -> Option<String> {
    if notes.is_empty() {
        return None;
    }
    let mut sorted = notes.to_vec();
    sorted.sort_by_key(|(n, _)| *n);
    let lines: Vec<String> = sorted
        .iter()
        .map(|(n, note)| {
            let note = note.trim();
            if note.is_empty() {
                format!("{n}.")
            } else {
                format!("{n}. {note}")
            }
        })
        .collect();
    Some(format!("{heading}\n{}", lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_arrow_head_points_at_the_tip() {
        let [left, tip, right] = arrow_head((0.0, 0.0), (100.0, 0.0), 4.0).expect("long enough");
        assert_eq!(tip, (100.0, 0.0));
        assert!(left.0 < 100.0 && right.0 < 100.0);
        assert!(left.1 * right.1 < 0.0, "wings on both sides");
        assert!(arrow_head((0.0, 0.0), (2.0, 0.0), 4.0).is_none());
    }

    #[test]
    fn a_box_drawn_backwards_is_the_same_box() {
        assert_eq!(rect((50.0, 40.0), (10.0, 20.0)), (10.0, 20.0, 40.0, 20.0));
    }

    #[test]
    fn badges_count_on_from_the_highest() {
        let marks = vec![
            Mark::Number {
                at: (1.0, 1.0),
                n: 1,
            },
            Mark::Box {
                from: (0.0, 0.0),
                to: (5.0, 5.0),
            },
            Mark::Number {
                at: (2.0, 2.0),
                n: 2,
            },
        ];
        assert_eq!(next_number(&marks), 3);
        assert_eq!(next_number(&[]), 1);
    }

    #[test]
    fn the_svg_parses_and_escapes_text() {
        let marks = vec![
            Mark::Arrow {
                from: (10.0, 10.0),
                to: (80.0, 60.0),
            },
            Mark::Box {
                from: (5.0, 5.0),
                to: (40.0, 30.0),
            },
            Mark::Number {
                at: (60.0, 20.0),
                n: 1,
            },
            Mark::Text {
                at: (10.0, 70.0),
                text: "a < b & \"c\"".into(),
            },
        ];
        let svg = svg(&marks, (100, 90), Sizes::at(1.0), "#31816d", "#ffffff");
        assert!(svg.contains("a &lt; b &amp; &quot;c&quot;"));
        assert!(resvg::usvg::Tree::from_str(&svg, &Default::default()).is_ok());
    }

    #[test]
    fn the_numbers_become_a_list_in_order() {
        let notes = vec![
            (2, "  ".to_string()),
            (1, "o campo volta vazio".to_string()),
        ];
        assert_eq!(
            notes_list("Na imagem:", &notes).as_deref(),
            Some("Na imagem:\n1. o campo volta vazio\n2.")
        );
        assert_eq!(notes_list("Na imagem:", &[]), None);
    }
}
