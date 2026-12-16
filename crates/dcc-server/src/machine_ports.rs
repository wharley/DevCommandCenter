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
}

fn tunnels() -> &'static Mutex<HashMap<(String, u16), Tunnel>> {
    static TUNNELS: OnceLock<Mutex<HashMap<(String, u16), Tunnel>>> = OnceLock::new();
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
    let key = (machine_id.to_string(), remote);
    {
        let mut open = tunnels().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(tunnel) = open.get_mut(&key) {
            if matches!(tunnel.child.try_wait(), Ok(None)) {
                return Ok(tunnel.local);
            }
            open.remove(&key);
        }
    }
    let local = local_port(remote).map_err(|error| error.to_string())?;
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
        key,
        Tunnel {
            local,
            child,
            _stdin: stdin,
        },
    );
    Ok(local)
}

/// The machine's tunnels, closed (it was removed or its route changed).
pub fn close_all(machine_id: &str) {
    tunnels()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|(machine, _), _| machine != machine_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tunnel_is_its_own_connection_to_the_machines_localhost() {
        let route = SshRoute {
            input: "vps".into(),
            host: "189.24.2.232".into(),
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
