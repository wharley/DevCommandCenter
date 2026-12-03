//! When a command run from the conversation may be typed into a new shell.
//!
//! Typed as soon as the PTY opens, it lands while the shell's startup still
//! runs, and anything there that reads one key takes its first letter
//! (oh-my-zsh's "Would you like to update? [Y/n]" turned `aws sso login`
//! into `ws sso login`). The line waits until the shell's line editor asks
//! for a command: zsh, fish and bash 5.1+ turn bracketed paste on right
//! then, and a startup `read` does not. A shell that never says so (sh,
//! macOS's bash 3.2) gets the line after a short wait instead.

use std::time::Duration;

use alacritty_terminal::term::TermMode;

use super::emulator::Emulator;

/// The shell's line editor waits for a command.
pub(super) fn line_editor_ready(emulator: &Emulator) -> bool {
    emulator.mode().contains(TermMode::BRACKETED_PASTE)
}

/// How long a queued line waits for that before it is typed anyway: longer
/// for the shells that always say it, so a question at their startup is
/// left for the person to answer.
pub(super) fn ready_fallback(shell: &str) -> Duration {
    let name = shell.rsplit(['/', '\\']).next().unwrap_or_default();
    if matches!(name, "zsh" | "fish") {
        Duration::from_secs(30)
    } else {
        Duration::from_secs(2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_waits_for_the_prompt_not_for_a_startup_question() {
        let mut emulator = Emulator::new(80, 24);
        emulator.feed(b"[oh-my-zsh] Would you like to update? [Y/n] ");
        assert!(!line_editor_ready(&emulator));
        emulator.feed(b"\r\n\x1b[01;32m\xe2\x9e\x9c  repo \x1b[K\x1b[?1h\x1b=\x1b[?2004h");
        assert!(line_editor_ready(&emulator));
        // The command runs: the editor lets go of the line.
        emulator.feed(b"\x1b[?2004l\r\r\n");
        assert!(!line_editor_ready(&emulator));
    }

    #[test]
    fn shells_that_always_signal_wait_longer() {
        assert_eq!(ready_fallback("/bin/zsh"), Duration::from_secs(30));
        assert_eq!(ready_fallback("/opt/homebrew/bin/fish"), Duration::from_secs(30));
        assert_eq!(ready_fallback("/bin/bash"), Duration::from_secs(2));
        assert_eq!(ready_fallback("/bin/sh"), Duration::from_secs(2));
    }
}
