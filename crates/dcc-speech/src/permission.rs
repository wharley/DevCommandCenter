//! The microphone permission. On macOS the system's prompt is asked for
//! before the first capture (a capture that waits on it hangs instead), and a
//! refusal is known up front. Call from a background thread: `ensure` waits
//! for the person's answer.

use std::time::Duration;

use crate::mic::MicError;

/// How long the system's prompt may stay open before the capture gives up.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    Granted,
    Denied,
    /// Not asked yet: the first capture shows the system's prompt.
    Undetermined,
}

/// The permission now, without asking.
pub fn status() -> Permission {
    imp::status()
}

/// Asks when needed (the system shows its prompt) and waits for the answer.
pub fn ensure() -> Result<(), MicError> {
    match status() {
        Permission::Granted => Ok(()),
        Permission::Denied => Err(MicError::Denied),
        Permission::Undetermined => match imp::request(ANSWER_TIMEOUT) {
            Some(true) => Ok(()),
            Some(false) => Err(MicError::Denied),
            None => Err(MicError::Failed(
                "no answer to the microphone prompt".into(),
            )),
        },
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::sync::mpsc;
    use std::time::Duration;

    use block2::RcBlock;
    use objc2::runtime::{AnyClass, Bool};
    use objc2_avf_audio::{AVAudioApplication, AVAudioApplicationRecordPermission};

    use super::Permission;

    /// `AVAudioApplication` is macOS 14+; older systems ask on capture.
    fn available() -> bool {
        AnyClass::get(c"AVAudioApplication").is_some()
    }

    pub fn status() -> Permission {
        if !available() {
            return Permission::Granted;
        }
        let permission = unsafe { AVAudioApplication::sharedInstance().recordPermission() };
        match permission {
            AVAudioApplicationRecordPermission::Granted => Permission::Granted,
            AVAudioApplicationRecordPermission::Denied => Permission::Denied,
            _ => Permission::Undetermined,
        }
    }

    pub fn request(timeout: Duration) -> Option<bool> {
        if !available() {
            return Some(true);
        }
        let (tx, rx) = mpsc::sync_channel::<bool>(1);
        let block = RcBlock::new(move |granted: Bool| {
            let _ = tx.try_send(granted.as_bool());
        });
        unsafe { AVAudioApplication::requestRecordPermissionWithCompletionHandler(&block) };
        rx.recv_timeout(timeout).ok()
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use std::time::Duration;

    use super::Permission;

    pub fn status() -> Permission {
        Permission::Granted
    }

    pub fn request(_timeout: Duration) -> Option<bool> {
        Some(true)
    }
}
