//! The machine through the system's `ssh` (Zed, Synara, T3): it already
//! knows `~/.ssh/config`, the agent and ProxyJump. DCC keeps its own
//! `known_hosts` and key under `~/.dcc/ssh`, checks the host key before
//! anything is typed (`host_key`), and shares one connection between the
//! steps (ControlMaster), so a password is asked once and never stored: it
//! reaches `ssh` through `SSH_ASKPASS`, from this process's memory.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use super::host_key::{self, HostKey, Trust};

/// Where the person said, resolved by `ssh -G` (an alias of `~/.ssh/config`
/// becomes its host, port and user).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// What was typed: an address or an alias, as `ssh` is given it.
    pub input: String,
    pub host: String,
    pub port: u16,
    pub user: String,
}

/// How to get in.
#[derive(Clone)]
pub enum Auth {
    /// Typed once; used to put DCC's key there.
    Password(String),
    /// The agent, `~/.ssh/config`'s keys and DCC's own.
    Keys,
    /// A key file the person picked ("ou usar minha chave SSH").
    KeyFile(PathBuf),
}

/// What went wrong reaching the machine, said once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SshError {
    /// The machine does not answer on that address and port.
    Unreachable(String),
    /// Wrong password or no key it accepts.
    Denied,
    /// Its key is not the kept one.
    HostKey,
    /// The command ran too long.
    TimedOut,
    Failed(String),
}

impl std::fmt::Display for SshError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreachable(why) => write!(f, "a máquina não respondeu ({why})"),
            Self::Denied => write!(f, "a máquina recusou a senha ou a chave"),
            Self::HostKey => write!(f, "a chave da máquina não é a que foi confirmada"),
            Self::TimedOut => write!(f, "a máquina demorou demais para responder"),
            Self::Failed(why) => write!(f, "{why}"),
        }
    }
}

/// `~/.dcc/ssh`: DCC's key, its `known_hosts`, the shared connections.
pub fn ssh_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".dcc")
        .join("ssh")
}

/// Reads `ssh -G`'s answer: the host, port and user it would use.
pub fn parse_resolved(input: &str, output: &str) -> Option<Target> {
    let mut host = None;
    let mut port = None;
    let mut user = None;
    for line in output.lines() {
        let Some((key, value)) = line.split_once(' ') else {
            continue;
        };
        match key {
            "hostname" => host = Some(value.trim().to_string()),
            "port" => port = value.trim().parse().ok(),
            "user" => user = Some(value.trim().to_string()),
            _ => {}
        }
    }
    Some(Target {
        input: input.to_string(),
        host: host?,
        port: port.unwrap_or(22),
        user: user?,
    })
}

/// Resolves what the person typed, with the port and user they gave.
pub async fn resolve(
    input: &str,
    port: Option<u16>,
    user: Option<&str>,
) -> Result<Target, SshError> {
    let mut command = Command::new("ssh");
    command.arg("-G");
    if let Some(port) = port {
        command.args(["-p", &port.to_string()]);
    }
    if let Some(user) = user.filter(|user| !user.trim().is_empty()) {
        command.args(["-l", user.trim()]);
    }
    command.arg("--").arg(input.trim());
    let output = command
        .output()
        .await
        .map_err(|error| SshError::Failed(format!("o ssh deste Mac não rodou: {error}")))?;
    let text = String::from_utf8_lossy(&output.stdout);
    parse_resolved(input.trim(), &text)
        .ok_or_else(|| SshError::Failed("endereço inválido".to_string()))
}

/// The keys the machine offers, without logging in.
pub async fn scan(target: &Target) -> Result<Vec<HostKey>, SshError> {
    let output = tokio::time::timeout(
        Duration::from_secs(15),
        Command::new("ssh-keyscan")
            .args([
                "-T",
                "10",
                "-p",
                &target.port.to_string(),
                "--",
                &target.host,
            ])
            .stderr(Stdio::null())
            .output(),
    )
    .await
    .map_err(|_| SshError::Unreachable("sem resposta em 15 s".to_string()))?
    .map_err(|error| SshError::Failed(error.to_string()))?;
    let keys = host_key::parse_scan(&String::from_utf8_lossy(&output.stdout));
    if keys.is_empty() {
        return Err(SshError::Unreachable(format!(
            "nada respondeu em {}:{}",
            target.host, target.port
        )));
    }
    Ok(keys)
}

/// What DCC's `known_hosts` says of the keys the machine offered.
pub fn trust_state(dir: &Path, target: &Target, offered: &[HostKey]) -> Option<Trust> {
    let known = std::fs::read_to_string(dir.join("known_hosts")).unwrap_or_default();
    host_key::check(&known, &target.host, target.port, offered)
}

/// Keeps the confirmed key.
pub fn trust(dir: &Path, target: &Target, key: &HostKey) -> std::io::Result<()> {
    host_key::trust(&dir.join("known_hosts"), &target.host, target.port, key)
}

/// DCC's own key for this computer (made once), as its public line.
pub async fn ensure_key(dir: &Path) -> Result<String, SshError> {
    let key = dir.join("id_ed25519");
    if !key.exists() {
        std::fs::create_dir_all(dir).map_err(|error| SshError::Failed(error.to_string()))?;
        let host = gethostname();
        let status = Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-C"])
            .arg(format!("dcc@{host}"))
            .arg("-f")
            .arg(&key)
            .status()
            .await
            .map_err(|error| SshError::Failed(error.to_string()))?;
        if !status.success() {
            return Err(SshError::Failed(
                "não deu para criar a chave do DCC".to_string(),
            ));
        }
    }
    std::fs::read_to_string(key.with_extension("pub"))
        .map(|line| line.trim().to_string())
        .map_err(|error| SshError::Failed(error.to_string()))
}

fn gethostname() -> String {
    std::process::Command::new("hostname")
        .arg("-s")
        .output()
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "mac".to_string())
}

/// The options every call shares: DCC's `known_hosts` only, strict, one
/// shared connection, quick to give up on a dead address.
pub fn options(dir: &Path, target: &Target, auth: &Auth) -> Vec<String> {
    let mut args = vec![
        format!("UserKnownHostsFile={}", dir.join("known_hosts").display()),
        "GlobalKnownHostsFile=/dev/null".to_string(),
        "StrictHostKeyChecking=yes".to_string(),
        // An alias keeps its ProxyJump and keys; the kept key is the host's.
        format!("HostKeyAlias={}", target.host),
        "ControlMaster=auto".to_string(),
        format!("ControlPath={}", control_dir().join("%C").display()),
        "ControlPersist=120".to_string(),
        "ConnectTimeout=15".to_string(),
        "ServerAliveInterval=10".to_string(),
        "ServerAliveCountMax=3".to_string(),
    ];
    match auth {
        Auth::Password(_) => args.extend([
            "BatchMode=no".to_string(),
            "PubkeyAuthentication=no".to_string(),
            "PreferredAuthentications=password,keyboard-interactive".to_string(),
            "NumberOfPasswordPrompts=1".to_string(),
        ]),
        Auth::Keys | Auth::KeyFile(_) => args.push("BatchMode=yes".to_string()),
    }
    args.into_iter()
        .flat_map(|option| ["-o".to_string(), option])
        .collect()
}

/// Says what `ssh`'s own failure (exit 255) was.
pub fn classify(stderr: &str) -> SshError {
    let lower = stderr.to_lowercase();
    if lower.contains("host key verification failed")
        || lower.contains("remote host identification has changed")
    {
        SshError::HostKey
    } else if lower.contains("permission denied") || lower.contains("too many authentication") {
        SshError::Denied
    } else if lower.contains("connection refused")
        || lower.contains("timed out")
        || lower.contains("no route to host")
        || lower.contains("could not resolve")
    {
        SshError::Unreachable(stderr.trim().lines().last().unwrap_or_default().to_string())
    } else {
        SshError::Failed(stderr.trim().to_string())
    }
}

/// The shared connections' sockets: a short private folder, since a Unix
/// socket path holds at most 104 bytes and `%C` alone takes 40 of them.
pub fn control_dir() -> PathBuf {
    #[cfg(unix)]
    // SAFETY: getuid has no preconditions and cannot fail.
    let uid = unsafe { libc::getuid() };
    #[cfg(not(unix))]
    let uid = 0;
    PathBuf::from(format!("/tmp/dcc-ssh-{uid}"))
}

fn ensure_control_dir() -> Result<(), SshError> {
    let dir = control_dir();
    std::fs::create_dir_all(&dir).map_err(|error| SshError::Failed(error.to_string()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|error| SshError::Failed(error.to_string()))?;
    }
    Ok(())
}

/// A script's output on the machine.
#[derive(Debug)]
pub struct Ran {
    pub stdout: String,
    pub stderr: String,
    pub code: Option<i32>,
}

/// Runs `script` with `sh -s` on the machine, at most `limit`.
pub async fn run(
    dir: &Path,
    target: &Target,
    auth: &Auth,
    script: &str,
    limit: Duration,
) -> Result<Ran, SshError> {
    std::fs::create_dir_all(dir).map_err(|error| SshError::Failed(error.to_string()))?;
    ensure_control_dir()?;
    let mut command = Command::new("ssh");
    command.args(options(dir, target, auth));
    // DCC's key, before the destination (after it, it is the remote command).
    let key = dir.join("id_ed25519");
    match auth {
        Auth::Keys if key.exists() => {
            command.arg("-i").arg(&key);
        }
        Auth::KeyFile(path) => {
            command.arg("-i").arg(path);
        }
        _ => {}
    }
    command
        .args(["-p", &target.port.to_string(), "-l", &target.user])
        .arg("--")
        .arg(&target.input)
        .arg("sh -s")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Auth::Password(secret) = auth {
        command
            .env("SSH_ASKPASS", askpass(dir)?)
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env("DISPLAY", ":0")
            .env("DCC_SSH_SECRET", secret);
    }
    let mut child = command
        .spawn()
        .map_err(|error| SshError::Failed(format!("o ssh deste Mac não rodou: {error}")))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(script.as_bytes()).await;
    }
    let output = tokio::time::timeout(limit, child.wait_with_output())
        .await
        .map_err(|_| SshError::TimedOut)?
        .map_err(|error| SshError::Failed(error.to_string()))?;
    let ran = Ran {
        stdout: String::from_utf8_lossy(&output.stdout).to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
        code: output.status.code(),
    };
    if ran.code == Some(255) {
        return Err(classify(&ran.stderr));
    }
    Ok(ran)
}

/// A helper that hands `ssh` the password from its environment: the file
/// holds no secret.
fn askpass(dir: &Path) -> Result<PathBuf, SshError> {
    let path = dir.join("askpass.sh");
    if !path.exists() {
        std::fs::write(&path, "#!/bin/sh\nprintf '%s\\n' \"$DCC_SSH_SECRET\"\n")
            .map_err(|error| SshError::Failed(error.to_string()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))
                .map_err(|error| SshError::Failed(error.to_string()))?;
        }
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_alias_resolves_to_its_host_port_and_user() {
        let out = "user root\nhostname 189.24.2.232\nport 2222\nidentityfile ~/.ssh/id\n";
        assert_eq!(
            parse_resolved("srv-hostinger", out),
            Some(Target {
                input: "srv-hostinger".into(),
                host: "189.24.2.232".into(),
                port: 2222,
                user: "root".into(),
            })
        );
        assert_eq!(parse_resolved("x", "port 22\n"), None);
    }

    #[test]
    fn ssh_failures_are_named_once() {
        assert_eq!(
            classify("root@1.2.3.4: Permission denied (publickey,password)."),
            SshError::Denied
        );
        assert_eq!(classify("Host key verification failed."), SshError::HostKey);
        assert!(matches!(
            classify("ssh: connect to host 1.2.3.4 port 22: Connection refused"),
            SshError::Unreachable(_)
        ));
        assert!(matches!(classify("weird"), SshError::Failed(_)));
    }

    #[test]
    fn the_calls_keep_to_dccs_known_hosts_and_never_ask_on_a_terminal() {
        let target = Target {
            input: "srv".into(),
            host: "189.24.2.232".into(),
            port: 22,
            user: "root".into(),
        };
        let dir = Path::new("/home/x/.dcc/ssh");
        let keys = options(dir, &target, &Auth::Keys).join(" ");
        assert!(keys.contains("StrictHostKeyChecking=yes"));
        assert!(keys.contains("UserKnownHostsFile=/home/x/.dcc/ssh/known_hosts"));
        assert!(keys.contains("BatchMode=yes"));
        let password = options(dir, &target, &Auth::Password("s".into())).join(" ");
        assert!(password.contains("NumberOfPasswordPrompts=1"));
        assert!(!password.contains("BatchMode=yes"));
    }
}
