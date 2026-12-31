//! The project's app, run by DCC while an agent tests it (`dcc_test_start`
//! with a command). An agent's sandbox keeps it from opening a port, and
//! opening it for every turn would give the agent everything else that
//! listens on this computer. So the person sees the command on the card, DCC
//! runs it in the task's folder, and it goes down with the test. On Unix a
//! small shell beside it takes it down, so it goes too when DCC is killed.

use std::io::Read;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A first build may take a while.
pub const READY_WAIT: Duration = Duration::from_secs(120);
const LOOK_EVERY: Duration = Duration::from_millis(250);
/// Holds until DCC lets go of its input (on purpose, or by ending in any
/// way), then asks the app's group to close, and closes it 3 s later.
/// `-s`: Ubuntu's `sh` (dash) takes a group in no other way.
#[cfg(unix)]
const WATCHER: &str = r#"trap '' TERM INT HUP
while read -r _; do :; done
kill -s TERM -- "-$1" 2>/dev/null || exit 0
for _ in 1 2 3 4 5 6; do sleep 0.5; kill -s 0 -- "-$1" 2>/dev/null || exit 0; done
kill -s KILL -- "-$1" 2>/dev/null"#;
const OUTPUT_KEPT: usize = 4000;

pub struct TestApp {
    child: Mutex<Child>,
    #[cfg(unix)]
    watcher: Child,
    output: Arc<Mutex<Vec<u8>>>,
}

/// The app's group goes down when this one's input closes.
#[cfg(unix)]
fn watcher(group: u32) -> std::io::Result<Child> {
    watcher_in("/bin/sh", group)
}

#[cfg(unix)]
fn watcher_in(shell: &str, group: u32) -> std::io::Result<Child> {
    use std::os::unix::process::CommandExt;
    Command::new(shell)
        .args(["-c", WATCHER, "dcc-test-app", &group.to_string()])
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

/// Where the app of `url` answers.
fn addresses(url: &str) -> Vec<SocketAddr> {
    let Ok(url) = url::Url::parse(url) else {
        return Vec::new();
    };
    let Some(port) = url.port_or_known_default() else {
        return Vec::new();
    };
    match url.host() {
        Some(url::Host::Ipv4(ip)) => vec![(ip, port).into()],
        Some(url::Host::Ipv6(ip)) => vec![(ip, port).into()],
        // `*.localhost` is this computer whatever the resolver says.
        Some(url::Host::Domain(_)) => ("localhost", port)
            .to_socket_addrs()
            .map(Iterator::collect)
            .unwrap_or_default(),
        None => Vec::new(),
    }
}

pub fn answers(url: &str) -> bool {
    addresses(url)
        .iter()
        .any(|address| TcpStream::connect_timeout(address, LOOK_EVERY).is_ok())
}

#[cfg(windows)]
fn shell(command: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let mut shell = Command::new("cmd");
    shell.args(["/C", command]).creation_flags(0x08000000);
    shell
}

/// As the project's own tasks run: the person's shell, with their PATH.
#[cfg(not(windows))]
fn shell(command: &str) -> Command {
    use std::os::unix::process::CommandExt;
    let program = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string());
    let mut shell = Command::new(program);
    // Its own group, so what it starts goes down with it.
    shell.args(["-lc", command]).process_group(0);
    shell
}

fn keep(mut from: impl Read + Send + 'static, output: Arc<Mutex<Vec<u8>>>) {
    std::thread::spawn(move || {
        let mut chunk = [0_u8; 2048];
        while let Ok(read @ 1..) = from.read(&mut chunk) {
            let mut kept = output.lock().unwrap_or_else(|lock| lock.into_inner());
            kept.extend_from_slice(&chunk[..read]);
            let extra = kept.len().saturating_sub(OUTPUT_KEPT);
            kept.drain(..extra);
        }
    });
}

impl TestApp {
    pub fn start(command: &str, folder: &str, env: &[(String, String)]) -> Result<Self, String> {
        let mut child = shell(command)
            .current_dir(folder)
            .envs(env.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("the command did not start: {error}"))?;
        #[cfg(unix)]
        let watcher = match watcher(child.id()) {
            Ok(watcher) => watcher,
            Err(error) => {
                unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
                let _ = child.wait();
                return Err(format!("the command did not start: {error}"));
            }
        };
        let output = Arc::new(Mutex::new(Vec::new()));
        if let Some(out) = child.stdout.take() {
            keep(out, output.clone());
        }
        if let Some(err) = child.stderr.take() {
            keep(err, output.clone());
        }
        Ok(Self {
            child: Mutex::new(child),
            #[cfg(unix)]
            watcher,
            output,
        })
    }

    /// The end of what it printed.
    pub fn output(&self) -> String {
        let kept = self.output.lock().unwrap_or_else(|lock| lock.into_inner());
        String::from_utf8_lossy(&kept).trim().to_string()
    }

    fn ended(&self) -> bool {
        let mut child = self.child.lock().unwrap_or_else(|lock| lock.into_inner());
        !matches!(child.try_wait(), Ok(None))
    }

    /// How it ended (well or not); none while it runs.
    pub fn finished(&self) -> Option<bool> {
        let mut child = self.child.lock().unwrap_or_else(|lock| lock.into_inner());
        match child.try_wait() {
            Ok(None) => None,
            Ok(Some(status)) => Some(status.success()),
            Err(_) => Some(false),
        }
    }

    /// Waits until `url` answers. `wanted` false: the test was stopped.
    pub async fn ready(
        &self,
        url: &str,
        wait: Duration,
        wanted: impl Fn() -> bool,
    ) -> Result<(), String> {
        let since = Instant::now();
        loop {
            // Before looking: another program may hold the address.
            let ended = self.ended();
            let looked = url.to_string();
            let up = tokio::task::spawn_blocking(move || answers(&looked))
                .await
                .unwrap_or(false);
            let problem = if !wanted() {
                "the test was stopped".to_string()
            } else if ended {
                "the command ended before the app answered".to_string()
            } else if up {
                return Ok(());
            } else if since.elapsed() > wait {
                format!("nothing answered on {url} after {}s", wait.as_secs())
            } else {
                tokio::time::sleep(LOOK_EVERY).await;
                continue;
            };
            let output = self.output();
            return Err(if output.is_empty() {
                problem
            } else {
                format!("{problem}. It printed:\n{output}")
            });
        }
    }
}

impl Drop for TestApp {
    #[cfg(unix)]
    fn drop(&mut self) {
        // Its input closes: the watcher does the rest, also while DCC closes.
        drop(self.watcher.stdin.take());
        let (app, watcher) = (
            self.child.get_mut().unwrap_or_else(|lock| lock.into_inner()).id() as i32,
            self.watcher.id() as i32,
        );
        std::thread::spawn(move || {
            for one in [app, watcher] {
                unsafe { libc::waitpid(one, std::ptr::null_mut(), 0) };
            }
        });
    }

    #[cfg(windows)]
    fn drop(&mut self) {
        let child = self.child.get_mut().unwrap_or_else(|lock| lock.into_inner());
        let _ = Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .output();
        let _ = child.wait();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    #[tokio::test]
    async fn the_app_answers_while_the_test_lasts_and_goes_down_with_what_it_started() {
        let dir = tempfile::tempdir().unwrap();
        let port = free_port();
        let url = format!("http://localhost:{port}/entrar");
        // The server is a child of the shell, as `yarn dev` leaves it.
        let command = "python3 -I -m http.server $APP_PORT --bind 127.0.0.1 & wait";
        let env = [("APP_PORT".to_string(), port.to_string())];
        let app = TestApp::start(command, dir.path().to_str().unwrap(), &env).unwrap();
        app.ready(&url, Duration::from_secs(30), || true).await.unwrap();
        assert!(answers(&url));
        drop(app);
        let since = Instant::now();
        while answers(&url) && since.elapsed() < Duration::from_secs(10) {
            tokio::time::sleep(LOOK_EVERY).await;
        }
        assert!(!answers(&url), "nothing is left running");
    }

    /// `/bin/sh` is bash on a Mac and dash on Ubuntu, a machine's system.
    #[test]
    fn every_systems_shell_takes_the_app_down() {
        use std::os::unix::process::CommandExt;
        for shell in ["/bin/sh", "/bin/dash", "/bin/bash"] {
            if !std::path::Path::new(shell).exists() {
                continue;
            }
            let mut app = Command::new("sleep").arg("60").process_group(0).spawn().unwrap();
            let mut watching = watcher_in(shell, app.id()).unwrap();
            drop(watching.stdin.take());
            let since = Instant::now();
            let gone = loop {
                if app.try_wait().unwrap().is_some() {
                    break true;
                }
                if since.elapsed() > Duration::from_secs(8) {
                    break false;
                }
                std::thread::sleep(Duration::from_millis(50));
            };
            let _ = app.kill();
            let _ = (app.wait(), watching.wait());
            assert!(gone, "{shell} left the app running");
        }
    }

    #[tokio::test]
    async fn the_app_goes_down_when_dcc_ends_without_closing_it() {
        let dir = tempfile::tempdir().unwrap();
        // It ignores being asked, as some servers do.
        let app = TestApp::start(
            "trap '' TERM; echo no ar; while true; do sleep 0.2; done",
            dir.path().to_str().unwrap(),
            &[],
        )
        .unwrap();
        let mut app = std::mem::ManuallyDrop::new(app);
        while app.output().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        // What the system does with a killed program: its files close.
        drop(app.watcher.stdin.take());
        let since = Instant::now();
        while !app.ended() && since.elapsed() < Duration::from_secs(15) {
            tokio::time::sleep(LOOK_EVERY).await;
        }
        assert!(app.ended());
        assert!(since.elapsed() > Duration::from_secs(2), "it was asked first");
        let _ = app.watcher.wait();
    }

    #[tokio::test]
    async fn an_app_that_does_not_come_up_says_what_it_printed() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_str().unwrap();
        let url = format!("http://localhost:{}", free_port());
        let app = TestApp::start("echo falta o .env >&2; exit 1", folder, &[]).unwrap();
        // The output is read by another thread.
        while app.output().is_empty() || !app.ended() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let error = app.ready(&url, READY_WAIT, || true).await.unwrap_err();
        assert!(error.contains("ended") && error.contains("falta o .env"), "{error}");
        let slow = TestApp::start("sleep 30", folder, &[]).unwrap();
        let error = slow.ready(&url, Duration::ZERO, || true).await.unwrap_err();
        assert!(error.contains("nothing answered"), "{error}");
        let error = slow.ready(&url, READY_WAIT, || false).await.unwrap_err();
        assert!(error.contains("stopped"), "{error}");
    }
}
