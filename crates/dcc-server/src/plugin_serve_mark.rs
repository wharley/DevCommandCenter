//! The plugin's backend (`dcc serve --plugin`) steps aside for the app.
//!
//! A Claude Code or Codex session with the DCC plugin starts that backend
//! when no app answers the local API. An app opened later must not run on top
//! of it: it would get a backend with no relay, agents' clocks or `dccd`, and
//! two processes would share one database. So the server leaves its pid in
//! the data folder; the app checks the pid is still that server, asks it to
//! leave (SIGTERM, the same clean exit as Ctrl-C) and hosts once the port is
//! free. The plugin then reaches the app's backend (`plugin_backend`).
//!
//! A request the server is still answering (a review runs for minutes) ends
//! with it: opening the app is the person's call, and the plugin's next call
//! reaches the app.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const FILE: &str = "plugin-serve.pid";
/// Leaving closes the shells, the memory sidecar and the database.
const LEAVE_WAIT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(200);

/// The running plugin's backend, for the app to find; gone when dropped.
pub struct PluginServeMark {
    path: PathBuf,
    pid: u32,
}

impl PluginServeMark {
    pub fn write(app_data_dir: &Path) -> Option<Self> {
        let path = app_data_dir.join(FILE);
        let pid = std::process::id();
        std::fs::write(&path, pid.to_string()).ok()?;
        Some(Self { path, pid })
    }
}

impl Drop for PluginServeMark {
    fn drop(&mut self) {
        // Only its own: a newer server may have written since.
        if read_pid(&self.path) == Some(self.pid) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn read_pid(path: &Path) -> Option<u32> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// Whether a process's arguments are `dcc serve --plugin`.
fn is_plugin_serve(cmd: &[String]) -> bool {
    cmd.iter().any(|arg| arg == "serve") && cmd.iter().any(|arg| arg == "--plugin")
}

/// Asks the plugin's backend to leave and waits, at most [`LEAVE_WAIT`],
/// until nothing answers on `port`. `true` once it got the signal, even if
/// it is still leaving: the caller hosts anyway (`Host::start` waits for the
/// data folder's lock). `false` when no plugin's backend runs for this folder:
/// the desktop or a plain `dcc serve` answers, and those stay.
pub fn ask_to_leave(app_data_dir: &Path, port: u16) -> bool {
    // A server from an engine before the mark (the plugin keeps the released
    // one) leaves none: what listens on the port is asked too.
    let asked = read_pid(&app_data_dir.join(FILE)).is_some_and(signal_leave)
        || listener_pid(port).is_some_and(signal_leave);
    if !asked {
        return false;
    }
    if !wait_until(LEAVE_WAIT, || !crate::host::api_answers_on(port)) {
        eprintln!("[DCC] the plugin's backend is still leaving; hosting anyway");
    }
    true
}

#[cfg(unix)]
fn signal_leave(pid: u32) -> bool {
    let mut system = sysinfo::System::new();
    let pid = sysinfo::Pid::from_u32(pid);
    // A plain refresh leaves the arguments empty.
    if !system.refresh_process_specifics(pid, sysinfo::ProcessRefreshKind::everything()) {
        return false;
    }
    system.process(pid).is_some_and(|process| {
        is_plugin_serve(process.cmd()) && process.kill_with(sysinfo::Signal::Term) == Some(true)
    })
}

/// The process listening on `port` on this machine, if `lsof` says.
#[cfg(unix)]
fn listener_pid(port: u16) -> Option<u32> {
    let output = std::process::Command::new("lsof")
        .args(["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-t"])
        .output()
        .ok()?;
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.trim().parse().ok())
}

#[cfg(not(unix))]
fn listener_pid(_port: u16) -> Option<u32> {
    None
}

/// No clean stop to ask for (`serve` only hears Ctrl-C there): it stays.
#[cfg(not(unix))]
fn signal_leave(_pid: u32) -> bool {
    false
}

fn wait_until(limit: Duration, done: impl Fn() -> bool) -> bool {
    let started = Instant::now();
    loop {
        if done() {
            return true;
        }
        if started.elapsed() > limit {
            return false;
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| arg.to_string()).collect()
    }

    #[test]
    fn only_the_plugins_serve_is_asked_to_leave() {
        assert!(is_plugin_serve(&args(&["/x/dcc", "serve", "--plugin"])));
        assert!(!is_plugin_serve(&args(&["/x/dcc", "serve"])));
        assert!(!is_plugin_serve(&args(&["/x/dcc", "mcp"])));
        assert!(!is_plugin_serve(&args(&["/x/dcc-native"])));
    }

    #[test]
    fn the_mark_goes_with_its_server_and_spares_a_newer_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let mark = PluginServeMark::write(dir.path()).unwrap();
        assert_eq!(read_pid(&path), Some(std::process::id()));
        drop(mark);
        assert!(!path.exists());

        let mark = PluginServeMark::write(dir.path()).unwrap();
        std::fs::write(&path, "1").unwrap();
        drop(mark);
        assert_eq!(read_pid(&path), Some(1));
    }

    #[test]
    fn no_mark_or_another_process_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!ask_to_leave(dir.path(), 1));
        // This test process is no `dcc serve --plugin`: never signalled.
        std::fs::write(dir.path().join(FILE), std::process::id().to_string()).unwrap();
        assert!(!ask_to_leave(dir.path(), 1));
    }

    #[cfg(unix)]
    #[test]
    fn the_plugins_serve_gets_a_clean_stop() {
        // `sh` with `serve --plugin` among its arguments stands in for it
        // (`; :` keeps it from turning into the `sleep`).
        let mut child = std::process::Command::new("sh")
            .args(["-c", "sleep 30; :", "serve", "--plugin"])
            .spawn()
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), child.id().to_string()).unwrap();
        // Port 1: nothing answers once it left.
        assert!(ask_to_leave(dir.path(), 1));
        let status = child.wait().unwrap();
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(status.signal(), Some(15));
    }

    #[cfg(unix)]
    #[test]
    fn what_listens_on_the_port_is_found_without_a_mark() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert_eq!(listener_pid(port), Some(std::process::id()));
        drop(listener);
        assert_eq!(listener_pid(port), None);
        // The listener is this test, no plugin's serve: left alone.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let dir = tempfile::tempdir().unwrap();
        assert!(!ask_to_leave(dir.path(), listener.local_addr().unwrap().port()));
    }
}
