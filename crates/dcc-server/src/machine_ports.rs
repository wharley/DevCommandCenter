//! A machine task's port on this computer (Orca, Superset, T3): `ssh -N -L`
//! with DCC's key over the machine's SSH route (`machine_ssh`), so
//! `localhost:<port>` on this Mac is the task's server there. The same port
//! number when it is free here, another one when not. One tunnel per port,
//! kept while it works; it ends with this DCC (its watcher reads a pipe
//! this process holds).

use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use tokio::io::AsyncReadExt;
use tokio::process::{Child, ChildStdin, Command};

use crate::machine_ssh::SshRoute;
use crate::server_install::ssh::{self, Auth};

struct Tunnel {
    local: u16,
    child: Child,
    /// Closing it ends the tunnel: the watcher's `read` returns.
    _stdin: ChildStdin,
    /// Only `forward_same` asked for it: closed with what needed the number.
    same: bool,
}

/// By machine, its port and the port here: one that must keep its number
/// (`forward_same`) may stand beside another opened when it was taken.
type Key = (String, u16, u16);

fn tunnels() -> &'static Mutex<HashMap<Key, Tunnel>> {
    static TUNNELS: OnceLock<Mutex<HashMap<Key, Tunnel>>> = OnceLock::new();
    TUNNELS.get_or_init(Default::default)
}

/// A free port here: `wanted` when nothing listens on it.
fn local_port(wanted: u16) -> std::io::Result<u16> {
    match std::net::TcpListener::bind(("127.0.0.1", wanted)) {
        Ok(listener) => Ok(listener.local_addr()?.port()),
        Err(_) => Ok(std::net::TcpListener::bind(("127.0.0.1", 0))?
            .local_addr()?
            .port()),
    }
}

/// `ssh`'s arguments: its own connection (not the shared one, which would
/// own the forward), failing when the forward cannot be made.
pub fn tunnel_args(dir: &Path, route: &SshRoute, local: u16, remote: u16) -> Vec<String> {
    let target = route.target();
    let mut args: Vec<String> = [
        "-o",
        "ControlMaster=no",
        "-o",
        "ControlPath=none",
        "-o",
        "ExitOnForwardFailure=yes",
        "-n",
        "-N",
        "-L",
    ]
    .iter()
    .map(|arg| arg.to_string())
    .collect();
    args.push(format!("127.0.0.1:{local}:127.0.0.1:{remote}"));
    // The first value of an option wins: the shared ones come after.
    args.extend(ssh::options(dir, &target, &Auth::Keys));
    let key = dir.join("id_ed25519");
    if key.exists() {
        args.extend(["-i".to_string(), key.display().to_string()]);
    }
    args.extend([
        "-p".to_string(),
        target.port.to_string(),
        "-l".to_string(),
        target.user.clone(),
        "--".to_string(),
        target.input.clone(),
    ]);
    args
}

/// `ssh` under a watcher: it exits with ssh, and kills ssh when its input
/// closes (this DCC stopped or the tunnel was dropped). A background job of
/// `sh` reads `/dev/null` unless told otherwise: hence fd 3.
const WATCHER: &str =
    r#"exec 3<&0; ssh "$@" & p=$!; (read _ <&3; kill "$p" 2>/dev/null) & wait "$p""#;

/// Opens (or finds) the tunnel to `remote` on the machine; answers the
/// port on this computer.
pub async fn forward(
    dir: &Path,
    machine_id: &str,
    route: &SshRoute,
    remote: u16,
) -> Result<u16, String> {
    if let Some(local) = working(machine_id, remote, None) {
        return Ok(local);
    }
    let local = local_port(remote).map_err(|error| error.to_string())?;
    open(dir, machine_id, route, (local, remote), false).await?;
    Ok(local)
}

/// Why the machine's port cannot have the same number here.
#[derive(Debug, PartialEq, Eq)]
pub enum SameError {
    /// Another program of this computer listens on it.
    Taken,
    Failed(String),
}

/// The tunnel to `port` on the machine, on the same number here: a server
/// that writes its own address into what it serves (Expo's Metro sends the
/// app to its own port) only works that way.
pub async fn forward_same(
    dir: &Path,
    machine_id: &str,
    route: &SshRoute,
    port: u16,
) -> Result<(), SameError> {
    if working(machine_id, port, Some(port)).is_some() {
        return Ok(());
    }
    if answers_here(port).await {
        return Err(SameError::Taken);
    }
    open(dir, machine_id, route, (port, port), true)
        .await
        .map_err(SameError::Failed)
}

/// Whether a program of this computer listens on `port`. Asked by
/// connecting: a bind on 127.0.0.1 succeeds beside one on every address.
async fn answers_here(port: u16) -> bool {
    for host in ["127.0.0.1", "::1"] {
        let tried = tokio::time::timeout(
            Duration::from_secs(1),
            tokio::net::TcpStream::connect((host, port)),
        );
        if matches!(tried.await, Ok(Ok(_))) {
            return true;
        }
    }
    false
}

/// The port here of a tunnel that is up (`local`, when it must be that
/// one); the ones that ended are dropped.
fn working(machine_id: &str, remote: u16, local: Option<u16>) -> Option<u16> {
    let mut open = tunnels().lock().unwrap_or_else(|e| e.into_inner());
    open.retain(|_, tunnel| matches!(tunnel.child.try_wait(), Ok(None)));
    open.iter_mut()
        .find(|((machine, port, _), tunnel)| {
            machine == machine_id
                && *port == remote
                && local.is_none_or(|local| local == tunnel.local)
        })
        .map(|(_, tunnel)| {
            // A task's port too: it stays as those do.
            tunnel.same &= local.is_some();
            tunnel.local
        })
}

async fn open(
    dir: &Path,
    machine_id: &str,
    route: &SshRoute,
    (local, remote): (u16, u16),
    same: bool,
) -> Result<(), String> {
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(WATCHER)
        .arg("sh")
        .args(tunnel_args(dir, route, local, remote))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("o ssh deste Mac não rodou: {error}"))?;
    let stdin = child.stdin.take().ok_or("sem entrada para o ssh")?;
    let started = Instant::now();
    loop {
        if let Ok(Some(_)) = child.try_wait() {
            let mut why = String::new();
            if let Some(mut stderr) = child.stderr.take() {
                let _ = stderr.read_to_string(&mut why).await;
            }
            return Err(ssh::classify(&why).to_string());
        }
        if tokio::net::TcpStream::connect(("127.0.0.1", local))
            .await
            .is_ok()
        {
            break;
        }
        if started.elapsed() > Duration::from_secs(20) {
            return Err("a máquina demorou demais para abrir a porta".into());
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    tunnels().lock().unwrap_or_else(|e| e.into_inner()).insert(
        (machine_id.to_string(), remote, local),
        Tunnel {
            local,
            child,
            _stdin: stdin,
            same,
        },
    );
    Ok(())
}

/// Closes the tunnels of `forward_same` nothing uses any more, so their
/// ports here are free again.
pub fn keep_same(used: impl Fn(&str, u16) -> bool) {
    tunnels()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|(machine, port, _), tunnel| !tunnel.same || used(machine, *port));
}

/// The machine's tunnels, closed (it was removed or its route changed).
pub fn close_all(machine_id: &str) {
    tunnels()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|(machine, ..), _| machine != machine_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tunnel_is_its_own_connection_to_the_machines_localhost() {
        let route = SshRoute {
            input: "vps".into(),
            host: "203.0.113.10".into(),
            port: 2222,
            user: "dcc".into(),
        };
        let args = tunnel_args(Path::new("/k"), &route, 41020, 3000);
        let joined = args.join(" ");
        assert!(joined.starts_with("-o ControlMaster=no -o ControlPath=none"));
        assert!(joined.contains("-n -N -L 127.0.0.1:41020:127.0.0.1:3000"));
        assert!(joined.ends_with("-p 2222 -l dcc -- vps"));
        // Its own ControlMaster comes before the shared one, which loses.
        let own = joined.find("ControlMaster=no").unwrap();
        let shared = joined.find("ControlMaster=auto").unwrap();
        assert!(own < shared);
    }

    #[test]
    fn a_port_taken_here_gets_another() {
        let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let busy = taken.local_addr().unwrap().port();
        assert_ne!(local_port(busy).unwrap(), busy);
    }

    #[tokio::test]
    async fn a_port_that_must_keep_its_number_sees_who_listens_on_every_address() {
        let taken = std::net::TcpListener::bind(("0.0.0.0", 0)).unwrap();
        let port = taken.local_addr().unwrap().port();
        assert!(answers_here(port).await);
        // Held without listening: a port let go could be another test's by now.
        let held = tokio::net::TcpSocket::new_v4().unwrap();
        held.bind(([127, 0, 0, 1], 0).into()).unwrap();
        assert!(!answers_here(held.local_addr().unwrap().port()).await);
    }

    /// The watcher's script parses, and ends what it started when its
    /// input closes.
    #[tokio::test]
    async fn the_watcher_ends_its_child_when_this_dcc_goes() {
        let script = WATCHER.replace("ssh \"$@\"", "sleep 30");
        let mut child = Command::new("sh")
            .arg("-c")
            .arg(script)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        // Alive while its input is open…
        // (`wait` would close the input first: look without it.)
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(
            matches!(child.try_wait(), Ok(None)),
            "the watcher ended its child at once"
        );
        // …and gone with it.
        drop(child.stdin.take());
        let ended = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
        assert!(ended.is_ok(), "the watcher kept running");
    }
}
