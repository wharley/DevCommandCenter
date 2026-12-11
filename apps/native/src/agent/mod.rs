//! A resident agent's face: the clay mascot in the agent's shape and
//! color, showing what it is doing (`clay`).

mod avatar;
mod clay;
mod face_file;
mod mood;
mod robot;

pub use avatar::{AgentAvatarView, rgb as avatar_rgb, same_color};
pub use face_file::FaceFile;
pub use mood::{MascotBlink, Mood, MoodAvatarView};
pub use robot::{AgentMascot, RobotState, robot_key};
