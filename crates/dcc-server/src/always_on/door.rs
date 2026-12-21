//! Claude's sandbox on Linux has a network of its own, where this machine's
//! 127.0.0.1 does not exist, and Claude Code has no setting to let one port
//! in. So each port kept on gets a door: a socket named after it, open only
//! while the port answers, which a sandboxed command reaches through
//! `open.sh` (Claude Code runs `CLAUDE_ENV_FILE` before each command, see
//! `sidecar/src/always-on-ports.mjs`). Only these ports get in: opening the
//! whole of localhost would hand over this server too.

use std::path::{Path, PathBuf};

/// Runs before each command of Claude's, in its shell: inside the sandbox
/// it puts each door's port back on 127.0.0.1, ready when the command
/// starts. The subshell keeps a `wait` of the command's from waiting on it.
#[cfg(any(target_os = "linux", test))]
fn script(dir: &Path) -> String {
    let dir = dir.display().to_string().replace('\'', r"'\''");
    format!(
        r#"if [ -n "$SANDBOX_RUNTIME" ]; then
  for dcc_port in $(ls '{dir}' 2>/dev/null); do
    case "$dcc_port" in *[!0-9]*) continue ;; esac
    ( socat "TCP4-LISTEN:$dcc_port,bind=127.0.0.1,fork,reuseaddr" "UNIX-CONNECT:"'{dir}'"/$dcc_port" >/dev/null 2>&1 & )
    dcc_try=0
    while [ "$dcc_try" -lt 50 ] && ! grep -qi "$(printf ':%04X 00000000:0000 0A' "$dcc_port")" /proc/net/tcp 2>/dev/null; do
      sleep 0.01
      dcc_try=$((dcc_try + 1))
    done
  done
  unset dcc_port dcc_try
fi
"#
    )
}

/// The folder of doors, empty: a server that died may have left some.
pub fn prepare(dir: &Path) -> std::io::Result<()> {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    super::store::private_dir(dir)?;
    #[cfg(target_os = "linux")]
    std::fs::write(dir.join("open.sh"), script(dir))?;
    Ok(())
}

/// Closes when dropped.
pub struct Door {
    path: PathBuf,
    #[cfg(unix)]
    serving: tokio::task::JoinHandle<()>,
}

impl Door {
    #[cfg(unix)]
    pub fn open(dir: &Path, port: u16) -> std::io::Result<Self> {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(port.to_string());
        let _ = std::fs::remove_file(&path);
        let listener = tokio::net::UnixListener::bind(&path)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        let serving = tokio::spawn(async move {
            while let Ok((mut inside, _)) = listener.accept().await {
                tokio::spawn(async move {
                    if let Ok(mut port) = tokio::net::TcpStream::connect(("127.0.0.1", port)).await
                    {
                        let _ = tokio::io::copy_bidirectional(&mut inside, &mut port).await;
                    }
                });
            }
        });
        Ok(Self { path, serving })
    }

    #[cfg(not(unix))]
    pub fn open(dir: &Path, port: u16) -> std::io::Result<Self> {
        Ok(Self {
            path: dir.join(port.to_string()),
        })
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        #[cfg(unix)]
        self.serving.abort();
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_is_plain_shell_and_does_nothing_outside_the_sandbox() {
        let dir = tempfile::tempdir().unwrap();
        // A folder with what a shell would trip on.
        let doors = dir.path().join("it's a home");
        prepare(&doors).unwrap();
        std::fs::write(doors.join("5544"), "").unwrap();
        let path = dir.path().join("open.sh");
        std::fs::write(&path, script(&doors)).unwrap();
        for shell in ["bash", "sh"] {
            let ran = std::process::Command::new(shell)
                .arg("-c")
                .arg(". \"$0\"; echo \"ran $dcc_port\"")
                .arg(&path)
                .env_remove("SANDBOX_RUNTIME")
                .output()
                .unwrap();
            assert!(ran.status.success() && ran.stderr.is_empty());
            assert_eq!(String::from_utf8_lossy(&ran.stdout), "ran \n");
        }
        // Doors a dead server left are gone at the next start.
        prepare(&doors).unwrap();
        assert!(!doors.join("5544").exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_door_leads_to_its_port_and_closes_with_it() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let dir = tempfile::tempdir().unwrap();
        let service = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = service.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut asked, _) = service.accept().await.unwrap();
            let mut said = [0; 4];
            asked.read_exact(&mut said).await.unwrap();
            asked.write_all(&said).await.unwrap();
        });
        let door = Door::open(dir.path(), port).unwrap();
        let path = dir.path().join(port.to_string());
        let mut inside = tokio::net::UnixStream::connect(&path).await.unwrap();
        inside.write_all(b"ping").await.unwrap();
        let mut back = String::new();
        inside.read_to_string(&mut back).await.unwrap();
        assert_eq!(back, "ping");
        drop(door);
        assert!(!path.exists());
    }
}
