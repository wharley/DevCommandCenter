//! The mascot as the approved mockup draws it
//! (`docs/mockups/agentes-equipe-viva.html`, local): a clay body — a
//! gradient, a fine grain, a soft highlight and a darker rim — in one of
//! eight colors (or ink, the coordinator's, inverted in the dark), eyes that
//! carry the mood, and a badge cut into the corner with the ground's color.
//!
//! One frame is one SVG string. Motion picks one of a few frames per loop
//! (`FRAMES`), so each frame is rasterized once and reused; below
//! `STILL_BELOW` the mascot holds its resting frame.

use std::fmt::Write as _;

/// The sizes a mascot is drawn at: mention/row, row/card, conversation and
/// team, big card and welcome, profile.
pub const SCALE: [f32; 5] = [16.0, 24.0, 32.0, 48.0, 88.0];
/// Smaller than this, a mascot holds still.
pub const STILL_BELOW: f32 = 32.0;
/// Smaller than this, it wears no badge.
pub const BADGE_FROM: f32 = 24.0;

/// The step of `SCALE` closest to `size`.
pub fn snap(size: f32) -> f32 {
    SCALE
        .into_iter()
        .min_by(|a, b| (a - size).abs().total_cmp(&(b - size).abs()))
        .unwrap_or(32.0)
}

/// The body's color. Older names land on the closest of the eight.
pub fn base(color: &str, dark: bool) -> &'static str {
    match color {
        "ink" if dark => "#ecebe6",
        "ink" => "#2b2a30",
        "orange" => "#f97316",
        "green" => "#16a34a",
        "violet" => "#8b5cf6",
        "red" | "pink" => "#ef4444",
        "teal" | "cyan" => "#0d9488",
        "yellow" | "amber" => "#e3a008",
        "gray" => "#6b7280",
        _ => "#3b82f6",
    }
}

/// `base` as `0xRRGGBB`, for tints drawn from it.
pub fn rgb(color: &str) -> u32 {
    u32::from_str_radix(base(color, false).trim_start_matches('#'), 16).unwrap_or(0x3b82f6)
}

/// The body's outline in a 100-unit box and how high its eyes sit.
fn outline(shape: &str) -> (&'static str, f32) {
    match shape {
        "drop" => (
            "M50 8 C60 26 82 42 82 62 A32 32 0 0 1 18 62 C18 42 40 26 50 8 Z",
            62.0,
        ),
        "block" => (
            "M36 16 H64 A22 22 0 0 1 86 38 V64 A22 22 0 0 1 64 86 H36 A22 22 0 0 1 14 64 V38 A22 22 0 0 1 36 16 Z",
            50.0,
        ),
        "ghost" => (
            "M18 50 A32 32 0 0 1 82 50 V84 L71.3 77 L60.7 85 L50 77 L39.3 85 L28.7 77 L18 84 Z",
            50.0,
        ),
        "cat" => (
            "M20 46 L24 14 L40 30 Q50 27 60 30 L76 14 L80 46 Q86 86 50 86 Q14 86 20 46 Z",
            55.0,
        ),
        "cloud" => (
            "M28 82 A18 18 0 0 1 20 48 A22 22 0 0 1 56 28 A21 21 0 0 1 84 50 A17 17 0 0 1 76 82 Z",
            58.0,
        ),
        // The octopus: a head over arms curling out.
        _ => (
            "M22 52 A28 28 0 0 1 78 52 V62 Q90 64 93 80 Q85 73 77 75 Q73 88 62 91 Q65 80 58 76 Q50 92 42 76 Q35 80 38 91 Q27 88 23 75 Q15 73 7 80 Q10 64 22 62 Z",
            48.0,
        ),
    }
}

/// What the face and body say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pose {
    Idle,
    Working,
    NeedsYou,
    Done,
    Asleep,
}

impl Pose {
    /// The loop it moves in, if it moves: (period in ms, frames).
    pub fn motion(self) -> Option<(u64, u32)> {
        match self {
            Pose::Working => Some((1800, 18)),
            Pose::NeedsYou => Some((1800, 12)),
            Pose::Done => Some((2400, 16)),
            _ => None,
        }
    }
}

/// The mark in the corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Badge {
    Running,
    NeedsYou,
    Done,
    Asleep,
}

/// The colors taken from the theme: the ground the badge is cut from and
/// the badge's own.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Inks {
    pub ground: String,
    pub attention: String,
    pub success: String,
    pub running: String,
    pub muted: String,
    pub muted_fg: String,
}

/// Everything one frame depends on.
#[derive(Clone, Debug, PartialEq)]
pub struct Look<'a> {
    pub shape: &'a str,
    pub color: &'a str,
    pub dark: bool,
    pub pose: Pose,
    pub badge: Option<Badge>,
    /// The eyes shut for a blink.
    pub blink: bool,
    /// Where the loop is, 0..1 (quantized by the caller).
    pub phase: f32,
    pub inks: &'a Inks,
    /// Varies the grain from one agent to the next.
    pub seed: u32,
}

/// Body and eyes moved for `pose` at `phase`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Motion {
    dy: f32,
    rotate: f32,
    sx: f32,
    sy: f32,
    eye_dx: f32,
}

const REST: Motion = Motion {
    dy: 0.0,
    rotate: 0.0,
    sx: 1.0,
    sy: 1.0,
    eye_dx: 0.0,
};

/// Linear between keyframes `(at, value)`, the first at 0 and the last at 1.
fn keys(t: f32, frames: &[(f32, f32)]) -> f32 {
    for pair in frames.windows(2) {
        let ((a, va), (b, vb)) = (pair[0], pair[1]);
        if t <= b {
            let k = if b > a { (t - a) / (b - a) } else { 1.0 };
            return va + (vb - va) * k;
        }
    }
    frames.last().map_or(0.0, |frame| frame.1)
}

/// The mockup's keyframes: `bob` + `look` while working, `lean` while it
/// needs the person, `hop` once done.
fn motion(pose: Pose, phase: f32) -> Motion {
    let t = phase.rem_euclid(1.0);
    match pose {
        Pose::Working => {
            // Two bobs per loop, one look across.
            let bob = (t * 2.0).fract();
            Motion {
                dy: keys(
                    bob,
                    &[
                        (0.0, 0.0),
                        (0.25, -2.5),
                        (0.5, 0.0),
                        (0.75, -2.5),
                        (1.0, 0.0),
                    ],
                ),
                rotate: keys(
                    bob,
                    &[
                        (0.0, 0.0),
                        (0.25, -3.0),
                        (0.5, 0.0),
                        (0.75, 3.0),
                        (1.0, 0.0),
                    ],
                ),
                eye_dx: keys(t, &[(0.0, 0.0), (0.3, -3.0), (0.65, 3.0), (1.0, 0.0)]),
                ..REST
            }
        }
        Pose::NeedsYou => {
            let wave = (1.0 - (t * std::f32::consts::TAU).cos()) / 2.0;
            Motion {
                rotate: -4.0 * wave,
                sx: 1.0 + 0.05 * wave,
                sy: 1.0 + 0.05 * wave,
                ..REST
            }
        }
        Pose::Done => Motion {
            dy: keys(
                t,
                &[
                    (0.0, 0.0),
                    (0.78, 0.0),
                    (0.86, -7.0),
                    (0.94, 0.0),
                    (1.0, 0.0),
                ],
            ),
            sy: keys(
                t,
                &[
                    (0.0, 1.0),
                    (0.7, 1.0),
                    (0.78, 0.9),
                    (0.86, 1.04),
                    (0.94, 0.96),
                    (1.0, 1.0),
                ],
            ),
            ..REST
        },
        _ => REST,
    }
}

/// `hex` mixed toward white (`amount` > 0) or black (< 0).
fn shade(hex: &str, amount: f32) -> String {
    let value = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0);
    let target = if amount < 0.0 { 0.0 } else { 255.0 };
    let amount = amount.abs();
    let mix = |channel: u32| {
        let channel = channel as f32;
        ((target - channel) * amount + channel).round() as u32
    };
    let (r, g, b) = (
        mix(value >> 16 & 0xff),
        mix(value >> 8 & 0xff),
        mix(value & 0xff),
    );
    format!("#{:06x}", (r << 16) | (g << 8) | b)
}

/// The two eyes for `pose`, `dx` across.
fn eyes(look: &Look, at: f32, dx: f32) -> String {
    let ink = if look.color == "ink" && look.dark {
        "#2b2a30"
    } else {
        "#1c1b22"
    };
    let mut out = String::new();
    for x in [39.0 + dx, 61.0 + dx] {
        let _ = match look.pose {
            Pose::Done => write!(
                out,
                r##"<path d="M{} {} Q{x} {} {} {}" stroke="{ink}" stroke-width="3.6" fill="none" stroke-linecap="round"/>"##,
                x - 6.0,
                at + 2.0,
                at - 7.0,
                x + 6.0,
                at + 2.0
            ),
            Pose::Asleep => write!(
                out,
                r##"<path d="M{} {at} Q{x} {} {} {at}" stroke="{ink}" stroke-width="3.2" fill="none" stroke-linecap="round"/>"##,
                x - 6.0,
                at + 5.0,
                x + 6.0
            ),
            _ => {
                let waiting = look.pose == Pose::NeedsYou;
                let rx = if waiting { 6.6 } else { 5.6 };
                let mut ry: f32 = match look.pose {
                    Pose::NeedsYou => 9.0,
                    Pose::Working => 5.4,
                    _ => 7.6,
                };
                if look.blink {
                    ry = 0.9;
                }
                let glint = if look.blink {
                    String::new()
                } else {
                    format!(
                        r##"<circle cx="{}" cy="{}" r="{}" fill="#fff" fill-opacity="0.95"/>"##,
                        x + 1.8,
                        at - ry / 2.6,
                        if waiting { 2.3 } else { 1.9 }
                    )
                };
                write!(
                    out,
                    r##"<ellipse cx="{x}" cy="{at}" rx="{rx}" ry="{ry}" fill="{ink}"/>{glint}"##
                )
            }
        };
    }
    out
}

/// The badge, cut out of the ground with a ring of its color.
fn badge(badge: Badge, inks: &Inks) -> String {
    let ring = &inks.ground;
    let disc = |fill: &str, r: f32| {
        format!(
            r##"<circle cx="84" cy="84" r="{r}" fill="{fill}" stroke="{ring}" stroke-width="5"/>"##
        )
    };
    match badge {
        Badge::Running => disc(&inks.running, 9.0),
        Badge::NeedsYou => format!(
            r##"{}<rect x="82.2" y="76" width="3.6" height="10" rx="1.8" fill="#111"/><circle cx="84" cy="90.6" r="2.1" fill="#111"/>"##,
            disc(&inks.attention, 13.0)
        ),
        Badge::Done => format!(
            r##"{}<path d="M78 84.5 L82.5 89 L90 80" stroke="#fff" stroke-width="3.4" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##,
            disc(&inks.success, 13.0)
        ),
        Badge::Asleep => format!(
            r##"{}<path d="M87 76 A8.5 8.5 0 1 0 91 89 A7 7 0 1 1 87 76 Z" fill="{}"/>"##,
            disc(&inks.muted, 13.0),
            inks.muted_fg
        ),
    }
}

/// One frame of the mascot at `size` (the badge shows from `BADGE_FROM`).
pub fn frame(look: &Look, size: f32) -> String {
    let (path, eye_y) = outline(look.shape);
    let base = base(look.color, look.dark);
    let ink_dark = look.color == "ink" && look.dark;
    let light = shade(base, if ink_dark { -0.02 } else { 0.42 });
    let deep = shade(base, if ink_dark { -0.35 } else { -0.32 });
    let shine = if look.color == "ink" && !look.dark {
        0.18
    } else {
        0.38
    };
    let moved = motion(look.pose, look.phase);
    // Scaled and turned around the body's foot, then lifted.
    let body_transform = format!(
        "translate(0 {}) translate(50 88) rotate({}) scale({} {}) translate(-50 -88)",
        moved.dy, moved.rotate, moved.sx, moved.sy
    );
    // Asleep is the color drained and a little faded.
    let body_style = if look.pose == Pose::Asleep {
        r#" opacity="0.78" filter="url(#s)""#
    } else {
        ""
    };
    let zz = if look.pose == Pose::Asleep && size >= 48.0 {
        format!(
            r##"<path d="M76 14h7l-7 8h7M87 4h5l-5 6h5" fill="none" stroke="{}" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"/>"##,
            look.inks.muted_fg
        )
    } else {
        String::new()
    };
    let corner = match look.badge {
        Some(mark) if size >= BADGE_FROM => badge(mark, look.inks),
        _ => String::new(),
    };
    let eyes = eyes(look, eye_y, moved.eye_dx);
    let seed = look.seed % 997;
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100"><defs><radialGradient id="g" cx="0.34" cy="0.28" r="0.78"><stop offset="0" stop-color="{light}"/><stop offset="0.5" stop-color="{base}"/><stop offset="1" stop-color="{deep}"/></radialGradient><filter id="n" x="0" y="0" width="1" height="1"><feTurbulence type="fractalNoise" baseFrequency="1.4" numOctaves="2" seed="{seed}"/><feColorMatrix values="0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 0.55 0"/><feComposite in2="SourceGraphic" operator="in"/></filter><filter id="b" x="-0.5" y="-0.5" width="2" height="2"><feGaussianBlur stdDeviation="3"/></filter><filter id="s" x="-0.2" y="-0.2" width="1.4" height="1.4"><feColorMatrix type="saturate" values="0.35"/></filter><clipPath id="c"><path d="{path}"/></clipPath></defs><ellipse cx="50" cy="94" rx="27" ry="4.2" fill="#000" fill-opacity="0.13"/><g transform="{body_transform}"{body_style}><path d="{path}" fill="url(#g)"/><g clip-path="url(#c)"><rect width="100" height="100" fill="{base}" filter="url(#n)" opacity="0.22"/><ellipse cx="36" cy="30" rx="13" ry="8" fill="#fff" fill-opacity="{shine}" filter="url(#b)"/><path d="{path}" fill="none" stroke="#000" stroke-opacity="0.14" stroke-width="5"/></g>{eyes}{zz}</g>{corner}</svg>"##
    )
}

/// `phase` on one of `frames` steps, so a loop reuses the same images.
pub fn quantize(phase: f32, frames: u32) -> f32 {
    let frames = frames.max(1) as f32;
    (phase.rem_euclid(1.0) * frames).floor() / frames
}

/// A stable number from `text`, so agents don't move in step.
pub fn seed(text: &str) -> u32 {
    text.bytes().fold(2_166_136_261u32, |hash, byte| {
        (hash ^ byte as u32).wrapping_mul(16_777_619)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inks() -> Inks {
        Inks {
            ground: "#ffffff".into(),
            attention: "#e8a33d".into(),
            success: "#2fa36b".into(),
            running: "#3b82f6".into(),
            muted: "#f2f2f2".into(),
            muted_fg: "#8e8e8e".into(),
        }
    }

    #[test]
    fn every_shape_pose_and_badge_parses() {
        let inks = inks();
        let poses = [
            Pose::Idle,
            Pose::Working,
            Pose::NeedsYou,
            Pose::Done,
            Pose::Asleep,
        ];
        let badges = [
            None,
            Some(Badge::Running),
            Some(Badge::NeedsYou),
            Some(Badge::Done),
            Some(Badge::Asleep),
        ];
        for shape in dcc_core::domain::agent::AGENT_AVATAR_SHAPES {
            for (pose, mark) in poses.into_iter().zip(badges) {
                for color in ["blue", "ink", "cyan"] {
                    for dark in [false, true] {
                        let look = Look {
                            shape,
                            color,
                            dark,
                            pose,
                            badge: mark,
                            blink: false,
                            phase: 0.4,
                            inks: &inks,
                            seed: 7,
                        };
                        let svg = frame(&look, 88.0);
                        assert!(
                            resvg::usvg::Tree::from_str(&svg, &Default::default()).is_ok(),
                            "{shape} {pose:?} {color}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn small_mascots_wear_no_badge_and_snap_to_the_scale() {
        let inks = inks();
        let look = Look {
            shape: "drop",
            color: "blue",
            dark: false,
            pose: Pose::NeedsYou,
            badge: Some(Badge::NeedsYou),
            blink: false,
            phase: 0.0,
            inks: &inks,
            seed: 1,
        };
        assert!(!frame(&look, 16.0).contains(&inks.attention));
        assert!(frame(&look, 24.0).contains(&inks.attention));
        assert_eq!(snap(13.0), 16.0);
        assert_eq!(snap(30.0), 32.0);
        assert_eq!(snap(56.0), 48.0);
        assert_eq!(snap(72.0), 88.0);
    }

    #[test]
    fn a_loop_reuses_a_few_frames_and_rests_where_it_starts() {
        let (_, frames) = Pose::Working.motion().unwrap();
        let steps: std::collections::HashSet<u32> = (0..1000)
            .map(|i| (quantize(i as f32 / 1000.0, frames) * 1000.0) as u32)
            .collect();
        assert_eq!(steps.len(), frames as usize);
        for pose in [Pose::Working, Pose::NeedsYou, Pose::Done] {
            assert_eq!(motion(pose, 0.0), REST, "{pose:?}");
        }
        assert!(motion(Pose::Done, 0.86).dy < -6.0, "the hop's top");
        assert_eq!(motion(Pose::Idle, 0.5), REST, "idle doesn't move");
    }

    #[test]
    fn older_colors_land_on_the_palette_and_ink_inverts() {
        assert_eq!(base("cyan", false), base("teal", false));
        assert_eq!(base("amber", false), base("yellow", false));
        assert_eq!(base("pink", false), base("red", false));
        assert_ne!(base("ink", false), base("ink", true));
        assert_eq!(rgb("blue"), 0x3b82f6);
    }
}
