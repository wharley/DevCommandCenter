//! The agent's face as a picture file, for the system notification that
//! names it (`ui::attention`, Synara's "notification with the mate's name
//! and face"): the mascot at rest in its shape and color, its eyes saying
//! whether it waits on the person or is done, drawn once per look into the
//! app's cache folder. No badge: the notification has its own ground.

use std::path::PathBuf;

use dcc_core::domain::agent::AgentAvatar;

use super::clay::{self, Inks, Look, Pose};

/// The picture's side, in pixels.
const PIXELS: u32 = 128;

/// A face to draw, owned so it can be drawn off the UI thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaceFile {
    shape: String,
    color: String,
    waiting: bool,
}

impl FaceFile {
    /// `avatar`'s face, waiting on the person or done.
    pub fn new(avatar: &AgentAvatar, waiting: bool) -> Self {
        Self {
            shape: avatar.shape.clone(),
            color: avatar.color.clone(),
            waiting,
        }
    }

    /// The PNG's name: the same look keeps the same file.
    fn name(&self) -> String {
        let pose = if self.waiting { "waiting" } else { "done" };
        format!("{}-{}-{pose}.png", self.shape, self.color)
    }

    /// The SVG of the face (light ground, resting frame).
    fn svg(&self) -> String {
        let inks = Inks {
            ground: "#ffffff".into(),
            attention: "#f59e0b".into(),
            success: "#16a34a".into(),
            running: "#3b82f6".into(),
            muted: "#e5e7eb".into(),
            muted_fg: "#6b7280".into(),
        };
        let look = Look {
            shape: &self.shape,
            color: &self.color,
            dark: false,
            pose: if self.waiting {
                Pose::NeedsYou
            } else {
                Pose::Done
            },
            badge: None,
            blink: false,
            phase: 0.0,
            inks: &inks,
            seed: clay::seed(&format!("{}{}", self.shape, self.color)),
        };
        clay::frame(&look, 88.0)
    }

    /// The file, drawn now if it is not there yet. Blocking: call it off
    /// the UI thread.
    pub fn path(&self) -> Option<PathBuf> {
        let dir = dirs::cache_dir()?
            .join("com.devcommandcenter.app")
            .join("faces");
        let path = dir.join(self.name());
        if path.exists() {
            return Some(path);
        }
        std::fs::create_dir_all(&dir).ok()?;
        let png = png(&self.svg())?;
        std::fs::write(&path, png).ok()?;
        Some(path)
    }
}

/// `svg` drawn at `PIXELS` square, as PNG bytes.
fn png(svg: &str) -> Option<Vec<u8>> {
    let tree = resvg::usvg::Tree::from_str(svg, &Default::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(PIXELS, PIXELS)?;
    let scale = PIXELS as f32 / tree.size().width();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn avatar(shape: &str, color: &str) -> AgentAvatar {
        AgentAvatar {
            shape: shape.into(),
            accessory: "none".into(),
            color: color.into(),
            arms: 3,
            eyes: "round".into(),
        }
    }

    #[test]
    fn a_face_is_a_png_named_by_its_look() {
        let face = FaceFile::new(&avatar("cat", "orange"), true);
        assert_eq!(face.name(), "cat-orange-waiting.png");
        let bytes = png(&face.svg()).expect("drawn");
        assert_eq!(&bytes[1..4], b"PNG");
        assert_ne!(
            FaceFile::new(&avatar("cat", "orange"), false).name(),
            face.name(),
            "done and waiting look different"
        );
    }
}
