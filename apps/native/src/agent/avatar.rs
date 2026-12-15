//! `AgentAvatarView`: an agent's mascot (`clay`) in a session's state —
//! working, needing the person, its result ready — at one of the scale's
//! sizes. It moves on the shared clock (`ui::pulse`) only from 32 px up.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use dcc_core::domain::agent::AgentAvatar;
use gpui::{App, RenderImage, Window, div, img, prelude::*, px};

use super::clay::{self, Badge, Inks, Look, Pose};
use crate::data::agents::AgentState;
use crate::theme::color::css_hex;
use crate::theme::{ActiveTheme, Appearance};
use crate::ui::pulse::Rate;

/// The tint of an agent's color, as `0xRRGGBB`.
pub fn rgb(color: &str) -> u32 {
    clay::rgb(color)
}

/// Whether two color names draw the same (an older name and its match).
pub fn same_color(a: &str, b: &str) -> bool {
    clay::base(a, false) == clay::base(b, false)
}

/// One frame rasterized here, at `pixels` square, kept for the app's life
/// (a few per agent and size). Drawn now rather than handed to `img` as an
/// SVG: GPUI loads a new image in the background and then redraws the view,
/// which every frame of a loop would do once.
type Rasters = Mutex<HashMap<(String, u32), Arc<RenderImage>>>;

fn raster(svg: String, pixels: u32) -> Option<Arc<RenderImage>> {
    static CACHE: OnceLock<Rasters> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let mut cache = cache.lock().expect("avatar cache");
    if let Some(image) = cache.get(&(svg.clone(), pixels)) {
        return Some(image.clone());
    }
    let tree = resvg::usvg::Tree::from_str(&svg, &Default::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pixels, pixels)?;
    let scale = pixels as f32 / tree.size().width();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    // GPUI draws BGRA, premultiplied as tiny-skia leaves it.
    let mut bytes = pixmap.take();
    for pixel in bytes.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let frame = image::RgbaImage::from_raw(pixels, pixels, bytes)?;
    let image = Arc::new(RenderImage::new(vec![image::Frame::new(frame)]));
    cache.insert((svg, pixels), image.clone());
    Some(image)
}

/// The theme's colors a mascot is drawn with.
pub(super) fn inks(cx: &App) -> (Inks, bool) {
    let theme = cx.theme();
    let colors = &theme.colors;
    (
        Inks {
            ground: css_hex(colors.background),
            attention: css_hex(colors.warning),
            success: css_hex(colors.success),
            running: css_hex(colors.info),
            muted: css_hex(colors.muted),
            muted_fg: css_hex(colors.muted_foreground),
        },
        theme.appearance == Appearance::Dark,
    )
}

/// A mascot drawn at `size` in `pose`, moving on the shared clock when the
/// pose moves and the size allows. `blink` shuts the eyes of a still one.
pub(super) fn mascot(
    id: gpui::ElementId,
    avatar: &AgentAvatar,
    (pose, badge): (Pose, Option<Badge>),
    blink: bool,
    size: f32,
    window: &Window,
    cx: &App,
) -> gpui::AnyElement {
    let size = clay::snap(size);
    let pixels = (size * window.scale_factor()).ceil() as u32;
    let (inks, dark) = inks(cx);
    let (shape, color) = (avatar.shape.clone(), avatar.color.clone());
    let grain = clay::seed(&format!("{shape}{color}"));
    let draw = move |phase: f32, blink: bool| {
        let look = Look {
            shape: &shape,
            color: &color,
            dark,
            pose,
            badge,
            blink,
            phase,
            inks: &inks,
            seed: grain,
        };
        div().size(px(size)).flex_shrink_0().children(
            raster(clay::frame(&look, size), pixels).map(|image| img(image).size(px(size))),
        )
    };
    let frame = div().flex_shrink_0().size(px(size));
    match pose.motion() {
        Some((period, frames)) if size >= clay::STILL_BELOW => {
            // Each placement starts its loop somewhere else.
            let offset = (clay::seed(&format!("{id:?}")) % 1000) as f32 / 1000.0;
            crate::ui::pulse_loop(
                id,
                Duration::from_millis(period),
                Rate::Half,
                move |phase| frame.child(draw(clay::quantize(phase + offset, frames), false)),
            )
            .into_any_element()
        }
        _ => frame.child(draw(0.0, blink)).into_any_element(),
    }
}

/// The pose and badge of a session in `state`.
fn session_pose(state: Option<AgentState>) -> (Pose, Option<Badge>) {
    match state {
        Some(AgentState::Working) => (Pose::Working, Some(Badge::Running)),
        Some(AgentState::NeedsYou) => (Pose::NeedsYou, Some(Badge::NeedsYou)),
        Some(AgentState::Done) => (Pose::Done, Some(Badge::Done)),
        Some(AgentState::Idle) | None => (Pose::Idle, None),
    }
}

#[derive(IntoElement)]
pub struct AgentAvatarView {
    id: gpui::ElementId,
    avatar: AgentAvatar,
    state: Option<AgentState>,
    size: f32,
    /// Never blinks: a mark, not a living face (the rail's Agentes).
    still: bool,
}

impl AgentAvatarView {
    pub fn new(
        id: impl Into<gpui::ElementId>,
        avatar: &AgentAvatar,
        state: Option<AgentState>,
        size: f32,
    ) -> Self {
        Self {
            id: id.into(),
            avatar: avatar.clone(),
            state,
            size,
            still: false,
        }
    }

    /// Held in its resting frame, eyes open.
    pub fn still(mut self) -> Self {
        self.still = true;
        self
    }
}

impl RenderOnce for AgentAvatarView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let look = session_pose(self.state);
        let blink = !self.still && look.0 == Pose::Idle && super::mood::blinking(cx);
        mascot(self.id, &self.avatar, look, blink, self.size, window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_state_has_its_pose_and_badge() {
        assert_eq!(session_pose(None), (Pose::Idle, None));
        assert_eq!(
            session_pose(Some(AgentState::Working)),
            (Pose::Working, Some(Badge::Running))
        );
        assert_eq!(
            session_pose(Some(AgentState::NeedsYou)),
            (Pose::NeedsYou, Some(Badge::NeedsYou))
        );
        assert_eq!(
            session_pose(Some(AgentState::Done)),
            (Pose::Done, Some(Badge::Done))
        );
    }
}
