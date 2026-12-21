//! One item while it is on: runs its command, says it is up only once its
//! port answers, asks again each minute, and turns it on again when the
//! command ends or the port goes quiet, waiting a little more each time.
//! What only the person can solve (an expired AWS access, a refused key, a
//! missing program) stops it there instead of trying forever.

use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dcc_infra::always_on::command;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::watch;

use super::door::Door;
use super::probe::{self, Answer};
use super::store::Item;
use super::{aws, Keeper, State};

/// Marks each process of an item, down to its grandchildren.
pub const MARK: &str = "DCC_ALWAYS_ON";

/// The times it goes by; tests go faster.
#[derive(Clone, Copy)]
pub struct Pace {
    /// A command whose port did not answer by then starts over.
    pub start: Duration,
    /// Between two looks while it starts.
    pub starting: Duration,
    /// Between two looks while it is up.
    pub up: Duration,
    /// One quiet look is asked again after this before it counts.
    pub again: Duration,
    /// Up for this long, its next fall counts from the first try.
    pub steady: Duration,
    /// Another program has the port: looked at again after this.
    pub busy: Duration,
    /// Before each new try.
    pub waits: [Duration; 6],
    /// From asked to end to ended.
    pub end: Duration,
}

const fn secs(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            start: secs(60),
            starting: secs(1),
            up: secs(60),
            again: secs(5),
            steady: secs(5 * 60),
            busy: secs(15),
            waits: [secs(1), secs(3), secs(10), secs(20), secs(40), secs(60)],
            end: secs(3),
        }
    }
}

pub type Stop = watch::Receiver<bool>;

/// `None` when asked to stop first.
async fn unless_stopped<T>(
    stop: &mut Stop,
    work: impl std::future::Future<Output = T>,
) -> Option<T> {
    tokio::select! {
        biased;
        _ = stop.wait_for(|stop| *stop) => None,
        done = work => Some(done),
    }
}

/// Runs `item` until `stop`, or until only the person can go on.
pub async fn keep(keeper: Arc<Keeper>, item: Item, mut stop: Stop) {
    let read = command::read(&item.command);
    let pace = keeper.pace;
    let mut attempt = 0u32;
    let mut fell = false;
    loop {
        if read.aws && !read.own_key && !keeper.has_access(&item, read.profile.as_deref()) {
            return keeper.set(
                &item.id,
                State::Key {
                    message: aws::NO_ACCESS.into(),
                },
            );
        }
        if read.aws && !aws::installed() {
            keeper.set(&item.id, State::Installing);
            match unless_stopped(&mut stop, keeper.install_aws()).await {
                None => return,
                Some(Ok(())) => {}
                Some(Err(message)) => {
                    keeper.note(&item.id, &message);
                    return keeper.set(&item.id, State::Failed { message });
                }
            }
        }
        if let Some(program) = read.program.as_deref().filter(|p| !super::has_program(p)) {
            return keeper.set(
                &item.id,
                State::Failed {
                    message: format!("Esta máquina não tem o programa {program}."),
                },
            );
        }
        while !probe::free(item.port) {
            keeper.set(&item.id, State::PortBusy);
            if unless_stopped(&mut stop, tokio::time::sleep(pace.busy))
                .await
                .is_none()
            {
                return;
            }
        }
        keeper.set(
            &item.id,
            match attempt {
                0 => State::Starting,
                attempt => State::Retrying { attempt, fell },
            },
        );
        let ran = match start(&keeper, &item) {
            Ok(mut child) => {
                let group = child.id();
                let watched = unless_stopped(
                    &mut stop,
                    watch(&keeper, &item, read.remote_port, &mut child),
                )
                .await;
                end(&mut child, group, pace.end).await;
                match watched {
                    None => return,
                    Some(up_for) => up_for,
                }
            }
            Err(error) => {
                keeper.note(&item.id, &format!("O comando não começou: {error}"));
                Duration::ZERO
            }
        };
        let said = keeper.last_run(&item.id);
        let needs = read
            .aws
            .then(|| aws::needs(&said, item.access.as_ref().map(|access| access.lasts)))
            .flatten();
        match needs {
            Some(aws::Needs::SignIn { first }) => {
                return keeper.set(&item.id, State::SignIn { first })
            }
            Some(aws::Needs::Key(message)) => {
                return keeper.set(
                    &item.id,
                    State::Key {
                        message: message.into(),
                    },
                )
            }
            None => {}
        }
        attempt = if ran >= pace.steady { 1 } else { attempt + 1 };
        fell |= !ran.is_zero();
        keeper.set(&item.id, State::Retrying { attempt, fell });
        let wait = pace.waits[(attempt as usize - 1).min(pace.waits.len() - 1)];
        if unless_stopped(&mut stop, tokio::time::sleep(wait))
            .await
            .is_none()
        {
            return;
        }
    }
}

fn start(keeper: &Arc<Keeper>, item: &Item) -> std::io::Result<Child> {
    keeper.note_start(&item.id);
    let mut shell = Command::new("bash");
    shell
        .arg("-c")
        .arg(command::foreground(&item.command))
        .current_dir(std::env::var_os("HOME").unwrap_or_else(|| "/".into()))
        .env("PATH", aws::search_path())
        .env(MARK, &item.id)
        .envs(keeper.access_env(&item.id))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // Its own group, so all it starts ends with it.
    #[cfg(unix)]
    shell.process_group(0);
    let mut child = shell.spawn()?;
    if let Some(stdout) = child.stdout.take() {
        tokio::spawn(keep_output(keeper.clone(), item.id.clone(), stdout));
    }
    if let Some(stderr) = child.stderr.take() {
        tokio::spawn(keep_output(keeper.clone(), item.id.clone(), stderr));
    }
    Ok(child)
}

async fn keep_output(keeper: Arc<Keeper>, id: String, stream: impl AsyncRead + Unpin) {
    let mut lines = BufReader::new(stream).split(b'\n');
    while let Ok(Some(line)) = lines.next_segment().await {
        keeper.output(&id, &String::from_utf8_lossy(&line));
    }
}

/// Until the command ends or its port goes quiet; answers how long it was
/// up.
async fn watch(
    keeper: &Arc<Keeper>,
    item: &Item,
    remote_port: Option<u16>,
    child: &mut Child,
) -> Duration {
    let pace = keeper.pace;
    let started = Instant::now();
    let mut up: Option<Instant> = None;
    let mut wait = pace.starting;
    let mut quiet = false;
    // Open while this command's port answers, so never to another program
    // that has the same port.
    let mut _door = None;
    loop {
        tokio::select! {
            status = child.wait() => {
                let how = match status {
                    Ok(status) => match status.code() {
                        Some(code) => format!("O comando terminou (código {code})."),
                        None => "O comando foi encerrado.".into(),
                    },
                    Err(error) => error.to_string(),
                };
                // What it printed last may still be on its way here.
                tokio::time::sleep(Duration::from_millis(100)).await;
                keeper.note(&item.id, &how);
                return up.map_or(Duration::ZERO, |up| up.elapsed());
            }
            _ = tokio::time::sleep(wait) => {}
        }
        let answer = probe::ask(item.port, remote_port).await;
        match (answer, up) {
            (Answer::Up, None) => {
                up = Some(Instant::now());
                _door = Door::open(&keeper.doors, item.port)
                    .map_err(|error| eprintln!("[DCC][always-on] door {}: {error}", item.port))
                    .ok();
                keeper.set(
                    &item.id,
                    State::Up {
                        since: chrono::Utc::now().timestamp(),
                    },
                );
                (wait, quiet) = (pace.up, false);
            }
            (Answer::Up, Some(_)) => (wait, quiet) = (pace.up, false),
            (_, Some(_)) if !quiet => (wait, quiet) = (pace.again, true),
            (answer, Some(up)) => {
                keeper.note(&item.id, &quiet_line(item.port, answer));
                return up.elapsed();
            }
            (answer, None) if started.elapsed() >= pace.start => {
                keeper.note(&item.id, &quiet_line(item.port, answer));
                return Duration::ZERO;
            }
            _ => {}
        }
    }
}

fn quiet_line(port: u16, answer: Answer) -> String {
    match answer {
        Answer::Silent => {
            format!("A porta {port} abriu, mas o que está do outro lado não respondeu.")
        }
        _ => format!("A porta {port} não respondeu."),
    }
}

/// Ends the command and all it started: asked first, then forced.
/// The shell may be gone and what it started not, so its group is `group`
/// from when it began.
async fn end(child: &mut Child, group: Option<u32>, within: Duration) {
    #[cfg(unix)]
    if let Some(group) = group.and_then(|id| i32::try_from(id).ok()) {
        signal_group(group, libc::SIGTERM);
        let _ = tokio::time::timeout(within, child.wait()).await;
        signal_group(group, libc::SIGKILL);
    }
    let _ = (group, within, child.kill().await);
}

#[cfg(unix)]
fn signal_group(group: i32, signal: i32) {
    if group > 1 {
        // SAFETY: kill only sends a signal; the group is the one the shell
        // was started in.
        unsafe { libc::kill(-group, signal) };
    }
}

/// Ends what an item left running when its shell was already gone, or when
/// this server died before it could: every process with the item's mark
/// (any item's, with none).
pub fn end_leftovers(id: Option<&str>) {
    #[cfg(target_os = "linux")]
    {
        let mark = match id {
            Some(id) => format!("{MARK}={id}"),
            None => format!("{MARK}="),
        };
        let marked = |environ: &[u8]| {
            environ.split(|byte| *byte == 0).any(|entry| match id {
                Some(_) => entry == mark.as_bytes(),
                None => entry.starts_with(mark.as_bytes()),
            })
        };
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return;
        };
        for entry in entries.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|pid| pid.parse::<i32>().ok())
            else {
                continue;
            };
            // Another user's cannot be read, and is not ours.
            if std::fs::read(entry.path().join("environ")).is_ok_and(|environ| marked(&environ)) {
                // SAFETY: kill only sends a signal, to a process read above
                // as started by an item.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = id;
}
