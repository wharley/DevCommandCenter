//! `git clone` / `git fetch` that give up only when the transfer stalls.
//! A fixed deadline killed big repositories on slow links halfway through
//! (and a killed clone leaves a half-made `.git` behind), so git runs with
//! `--progress` and is stopped only after a stretch with no output at all,
//! under a generous ceiling.

use std::{
    ffi::OsString,
    io::Read,
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use crate::{git_access::GitAccess, git_command::configure_git_command};

/// How long a transfer may go without printing anything.
pub const GIT_TRANSFER_IDLE_TIMEOUT: Duration = Duration::from_secs(120);
/// Ceiling for a transfer that keeps trickling.
pub const GIT_TRANSFER_MAX_DURATION: Duration = Duration::from_secs(60 * 60);

/// Keeps the tail of stderr, where git writes the reason it failed.
const STDERR_TAIL_BYTES: usize = 64 * 1024;

/// Runs `git <subcommand> --progress <rest…>` (`args[0]` is the subcommand,
/// `clone` or `fetch`) in `current_dir`.
pub fn run_git_transfer(
    mut args: Vec<OsString>,
    current_dir: Option<&Path>,
    access: &GitAccess,
    fallback: &str,
) -> Result<(), String> {
    if !args.is_empty() {
        args.insert(1, "--progress".into());
    }
    let mut command = Command::new("git");
    configure_git_command(&mut command);
    command.args(&args);
    command.envs(access.env().iter().map(|(key, value)| (key, value)));
    if let Some(dir) = current_dir {
        command.current_dir(dir);
    }
    run_watched(
        command,
        GIT_TRANSFER_IDLE_TIMEOUT,
        GIT_TRANSFER_MAX_DURATION,
        fallback,
    )
}

fn run_watched(
    mut command: Command,
    idle: Duration,
    max: Duration,
    fallback: &str,
) -> Result<(), String> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let mut stderr = child.stderr.take().ok_or("git stderr was not captured")?;
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let reader = thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        while let Ok(read) = stderr.read(&mut buffer) {
            if read == 0 || tx.send(buffer[..read].to_vec()).is_err() {
                break;
            }
        }
    });

    let started = Instant::now();
    let mut tail = Vec::new();
    loop {
        let wait = idle.min(max.saturating_sub(started.elapsed()));
        match rx.recv_timeout(wait) {
            Ok(chunk) => {
                tail.extend_from_slice(&chunk);
                if tail.len() > STDERR_TAIL_BYTES {
                    tail.drain(..tail.len() - STDERR_TAIL_BYTES);
                }
            }
            // Every writer closed stderr: git is finishing.
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                kill_tree(&mut child);
                let _ = child.wait();
                let _ = reader.join();
                return Err(if started.elapsed() >= max {
                    format!("git did not finish in {} min", max.as_secs() / 60)
                } else {
                    format!("git received nothing for {}s", idle.as_secs())
                });
            }
        }
    }
    let _ = reader.join();
    let status = child.wait().map_err(|error| error.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(failure_detail(&tail, fallback))
    }
}

fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    unsafe {
        libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL);
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .arg("/PID")
            .arg(child.id().to_string())
            .arg("/T")
            .arg("/F")
            .output();
    }
    let _ = child.kill();
}

/// stderr without the progress meter, so the error reads like before.
fn failure_detail(stderr: &[u8], fallback: &str) -> String {
    let text = String::from_utf8_lossy(stderr);
    let lines = text
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|line| !line.is_empty() && !is_progress_line(line))
        .collect::<Vec<_>>();
    if lines.is_empty() {
        fallback.to_string()
    } else {
        lines.join("\n")
    }
}

fn is_progress_line(line: &str) -> bool {
    line.starts_with("Cloning into")
        || line.starts_with("remote: Total")
        || line.contains("% (")
        || line.ends_with(", done.")
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn shell(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.arg("-c").arg(script);
        command
    }

    #[test]
    fn a_silent_transfer_is_stopped() {
        let error = run_watched(
            shell("sleep 5"),
            Duration::from_millis(200),
            Duration::from_secs(10),
            "failed",
        )
        .unwrap_err();
        assert!(error.contains("received nothing"), "{error}");
    }

    #[test]
    fn a_transfer_that_keeps_talking_outlives_the_idle_window() {
        let started = Instant::now();
        run_watched(
            shell("for i in 1 2 3 4 5 6; do echo tick >&2; sleep 0.1; done"),
            Duration::from_millis(400),
            Duration::from_secs(10),
            "failed",
        )
        .expect("keeps running while it prints");
        assert!(started.elapsed() > Duration::from_millis(400));
    }

    #[test]
    fn a_trickling_transfer_stops_at_the_ceiling() {
        let error = run_watched(
            shell("while true; do echo tick >&2; sleep 0.05; done"),
            Duration::from_secs(5),
            Duration::from_millis(300),
            "failed",
        )
        .unwrap_err();
        assert!(error.contains("did not finish"), "{error}");
    }

    #[test]
    fn a_failure_reports_git_words_without_the_meter() {
        let error = run_watched(
            shell(
                "printf 'Cloning into x...\\nReceiving objects:  12%% (1/8)\\rReceiving objects: 100%% (8/8), done.\\nfatal: early EOF\\n' >&2; exit 128",
            ),
            Duration::from_secs(5),
            Duration::from_secs(10),
            "git clone failed",
        )
        .unwrap_err();
        assert_eq!(error, "fatal: early EOF");
    }
}
