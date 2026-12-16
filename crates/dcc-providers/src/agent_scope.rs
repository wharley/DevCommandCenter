//! On a Linux machine DCC runs as a systemd user service, so every agent
//! process starts in a scope of its own (`systemd-run --user --scope`) inside
//! one slice for all agents, and the slice gets the limits T3 gives its
//! agents: about 4 GB stay free for the server and SSH, and the agents yield
//! CPU and disk to them. Their builds and tests (`cargo test`) inherit the
//! scope, so the limit covers what really eats the memory.
//!
//! The server cannot lower its own OOM score without root; the agents raise
//! theirs instead (`AGENT_OOM_SCORE`), so a kernel short of memory kills an
//! agent before the server. That needs no systemd and applies on any Linux.
//!
//! Without a user manager to talk to (a container, a test, a machine where
//! the probe fails), the agent starts as before: the scope is a guard, never
//! a reason not to start.

#[cfg(target_os = "linux")]
use std::path::PathBuf;

/// The slice every agent's scope goes in.
pub const AGENT_SLICE: &str = "app-dcc-agents.slice";

/// Above the user manager's services (200), far from the ceiling.
pub const AGENT_OOM_SCORE: i32 = 700;

/// `AGENT_OOM_SCORE` as written between fork and exec, where nothing may
/// allocate.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const OOM_SCORE_TEXT: &[u8] = b"700";

const GIB: u64 = 1024 * 1024 * 1024;

/// The slice's memory limits for a machine with `total` bytes: the agents
/// are throttled with ~6 GB left and killed with ~4 GB left (at least half
/// and three quarters of the RAM go to them). Without swap a soft limit
/// only stalls every agent and never reaches the kill, so there is none.
pub fn slice_memory_limits(total: u64, has_swap: bool) -> (Option<u64>, u64) {
    let high = has_swap.then(|| total.saturating_sub(6 * GIB).max(total / 2));
    let max = total.saturating_sub(4 * GIB).max(total / 4 * 3);
    (high, max)
}

/// `systemctl --user set-property` arguments for the slice.
pub fn slice_properties(total: u64, has_swap: bool) -> Vec<String> {
    let (high, max) = slice_memory_limits(total, has_swap);
    let mut properties = vec![
        "--user".to_string(),
        "set-property".to_string(),
        "--runtime".to_string(),
        AGENT_SLICE.to_string(),
    ];
    if let Some(high) = high {
        properties.push(format!("MemoryHigh={high}"));
    }
    properties.extend([
        format!("MemoryMax={max}"),
        // CPU and disk go to the server first when both want them.
        "CPUWeight=10".to_string(),
        "IOWeight=10".to_string(),
        // Below logind's per-user task limit, leaving forks for the server.
        "TasksMax=25%".to_string(),
    ]);
    properties
}

/// A scope's unit name: the program's name, so `systemctl --user` reads
/// which agent it is, and a random tail.
pub fn scope_unit(program: &std::ffi::OsStr) -> String {
    let name: String = std::path::Path::new(program)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .take(32)
        .collect();
    let name = if name.is_empty() {
        "agent".into()
    } else {
        name
    };
    let tail = &uuid::Uuid::new_v4().simple().to_string()[..8];
    format!("dcc-{name}-{tail}.scope")
}

/// The arguments that start `program` in a scope of its own; the caller's
/// arguments follow them.
pub fn scope_args(program: &std::ffi::OsStr) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = [
        "--user",
        "--scope",
        "--quiet",
        "--collect",
        // systemd's 90 s would outlast DCC's own wait for a stopped agent.
        "--property=TimeoutStopSec=10s",
        // A build the kernel kills for memory dies alone: the agent stays
        // and reads that its `cargo test` was killed (systemd's default
        // stops the whole scope, the agent with it).
        "--property=OOMPolicy=continue",
    ]
    .into_iter()
    .map(Into::into)
    .collect();
    args.push(format!("--slice={AGENT_SLICE}").into());
    args.push(format!("--unit={}", scope_unit(program)).into());
    args.push("--".into());
    args.push(program.to_owned());
    args
}

/// `systemd-run`, when this process can start scopes: found, a user
/// manager answering, and the slice's limits set. Asked once per process.
#[cfg(target_os = "linux")]
pub(crate) fn systemd_run() -> Option<&'static PathBuf> {
    static FOUND: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    FOUND.get_or_init(probe).as_ref()
}

#[cfg(target_os = "linux")]
fn probe() -> Option<PathBuf> {
    use std::process::{Command, Stdio};
    if cfg!(test) || std::env::var_os("DCC_AGENT_SCOPE").is_some_and(|value| value == "0") {
        return None;
    }
    let found = |name: &str| {
        ["/usr/bin", "/bin", "/usr/local/bin"]
            .iter()
            .map(|dir| PathBuf::from(dir).join(name))
            .find(|path| path.is_file())
    };
    let (run, systemctl) = (found("systemd-run")?, found("systemctl")?);
    let quiet = |command: &mut Command| {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    };
    let (total, has_swap) = memory()?;
    if !quiet(Command::new(&systemctl).args(slice_properties(total, has_swap))) {
        return None;
    }
    let mut check = Command::new(&run);
    check.args(scope_args("true".as_ref()));
    quiet(&mut check).then_some(run)
}

/// The RAM and whether there is swap, from `/proc/meminfo`.
#[cfg(target_os = "linux")]
fn memory() -> Option<(u64, bool)> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kib = |key: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(key))
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|value| value.parse::<u64>().ok())
            .map(|value| value * 1024)
    };
    Some((kib("MemTotal:")?, kib("SwapTotal:").unwrap_or(0) > 0))
}

/// In the forked child, before exec: makes the agent the kernel's first
/// pick when memory runs out. Only `open`/`write`/`close`, which are safe
/// between fork and exec.
#[cfg(target_os = "linux")]
pub(crate) fn raise_oom_score() {
    const PATH: &[u8] = b"/proc/self/oom_score_adj\0";
    const SCORE: &[u8] = OOM_SCORE_TEXT;
    // SAFETY: plain system calls on a NUL-terminated path and a constant
    // buffer; a score it cannot write changes nothing else.
    unsafe {
        let fd = libc::open(PATH.as_ptr().cast(), libc::O_WRONLY | libc::O_CLOEXEC);
        if fd >= 0 {
            let _ = libc::write(fd, SCORE.as_ptr().cast(), SCORE.len());
            libc::close(fd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_16_gb_machine_keeps_4_gb_for_the_server() {
        // The VPS: 16 GB, no swap.
        assert_eq!(slice_memory_limits(16 * GIB, false), (None, 12 * GIB));
        // With swap, the agents are throttled before the kill.
        assert_eq!(
            slice_memory_limits(16 * GIB, true),
            (Some(10 * GIB), 12 * GIB)
        );
        // A small machine still gives its agents three quarters and half.
        assert_eq!(slice_memory_limits(8 * GIB, true), (Some(4 * GIB), 6 * GIB));
    }

    #[test]
    fn the_slice_yields_to_the_server() {
        let properties = slice_properties(16 * GIB, false);
        assert_eq!(
            &properties[..4],
            ["--user", "set-property", "--runtime", AGENT_SLICE]
        );
        assert!(properties.contains(&format!("MemoryMax={}", 12 * GIB)));
        assert!(!properties.iter().any(|p| p.starts_with("MemoryHigh")));
        assert!(properties.contains(&"CPUWeight=10".to_string()));
        assert!(properties.contains(&"TasksMax=25%".to_string()));
    }

    #[test]
    fn the_agent_runs_after_the_scope_s_own_arguments() {
        let args = scope_args("/home/dcc/.local/bin/claude".as_ref());
        let args: Vec<String> = args.iter().map(|a| a.to_string_lossy().into()).collect();
        assert_eq!(&args[..2], ["--user", "--scope"]);
        assert!(args.contains(&format!("--slice={AGENT_SLICE}")));
        assert!(args.contains(&"--property=OOMPolicy=continue".to_string()));
        let unit = args.iter().find_map(|a| a.strip_prefix("--unit=")).unwrap();
        assert!(
            unit.starts_with("dcc-claude-") && unit.ends_with(".scope"),
            "{unit}"
        );
        assert_eq!(
            &args[args.len() - 2..],
            ["--", "/home/dcc/.local/bin/claude"]
        );
    }

    #[test]
    fn the_written_score_is_the_agents_score() {
        assert_eq!(OOM_SCORE_TEXT, AGENT_OOM_SCORE.to_string().as_bytes());
    }

    #[test]
    fn a_scope_name_has_only_what_systemd_takes() {
        let unit = scope_unit("cursor agent.v2".as_ref());
        assert!(unit.starts_with("dcc-cursor-agent-v2-"), "{unit}");
        assert!(scope_unit("".as_ref()).starts_with("dcc-agent-"));
    }
}
