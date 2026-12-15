//! Pairing over SSH: nobody sits at a server to approve this Mac, so the
//! Mac asks the machine's own API (on its loopback, through the SSH it is
//! already in) for a `dcc://pair#…` link, starts pairing with it, and
//! approves there the one request whose key fingerprint is this Mac's own.
//! Any other request is left alone. From then on it is a machine like any
//! other, reached through the relay.

use std::path::Path;
use std::time::Duration;

use super::scripts::{self, quote, DONE};
use super::ssh::{self, Auth, SshError, Target};
use crate::machines::{MachineError, MachineRegistry, MachineSummary};

/// The machine's API key and port, from its `http-config.json`, then the
/// call; shared by the scripts below.
const API: &str = r#"conf="$HOME/.dcc/http-config.json"
key=$(grep -o '"api_key": *"[^"]*"' "$conf" | sed 's/.*"\([^"]*\)"$/\1/')
port=$(grep -o '"port": *[0-9]*' "$conf" | grep -o '[0-9]*$')
api() { curl -fsS -m 10 -H "x-api-key: $key" -H 'content-type: application/json' "$@"; }
base="http://127.0.0.1:${port:-9876}/api/v1/remote/pairing"
"#;

/// A new link to pair with. Prints `link=`.
pub fn offer() -> String {
    format!(
        r#"set -e
{API}offer=$(api -X POST "$base/offers")
link=$(printf '%s' "$offer" | sed -n 's/.*"url":"\([^"]*\)".*/\1/p')
[ -n "$link" ] || {{ echo "error=no-offer"; exit 3; }}
echo "link=$link"
echo {DONE}
"#
    )
}

/// Waits up to `seconds` for the request with this fingerprint and
/// approves it; a request from any other key is never touched.
pub fn approve(fingerprint: &str, seconds: u32) -> String {
    let fingerprint = quote(&format!("\"fingerprint\":\"{fingerprint}\""));
    format!(
        r#"set -e
{API}i=0
while [ "$i" -lt {seconds} ]; do
  id=$(api "$base/approvals" | tr '{{' '\n' | grep -F {fingerprint} | sed -n 's/.*"id":"\([^"]*\)".*/\1/p' | head -n1 || true)
  if [ -n "$id" ]; then
    api -X POST "$base/approvals/$id" -d '{{"approve":true}}' >/dev/null
    echo "approved=$id"
    echo {DONE}
    exit 0
  fi
  i=$((i + 1))
  sleep 1
done
echo "error=no-request"
exit 4
"#
    )
}

#[derive(Debug)]
pub enum PairError {
    Ssh(SshError),
    /// The machine did not give a link or never saw this Mac's request.
    Machine(String),
    /// This Mac's side of pairing failed.
    Pair(MachineError),
}

impl std::fmt::Display for PairError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ssh(error) => write!(f, "{error}"),
            Self::Machine(why) => write!(f, "{why}"),
            Self::Pair(error) => write!(f, "{error}"),
        }
    }
}

/// How long the machine waits for this Mac's request to arrive.
const APPROVE_SECONDS: u32 = 90;

/// Pairs this DCC with the machine it installed, named `name`.
pub async fn pair(
    dir: &Path,
    target: &Target,
    machines: &MachineRegistry,
    name: Option<String>,
) -> Result<MachineSummary, PairError> {
    let ran = ssh::run(dir, target, &Auth::Keys, &offer(), Duration::from_secs(30))
        .await
        .map_err(PairError::Ssh)?;
    let (values, done) = scripts::read(&ran.stdout);
    let link = scripts::value(&values, "link")
        .filter(|_| done)
        .ok_or_else(|| {
            PairError::Machine(format!(
                "a máquina não deu um link de pareamento ({})",
                format!("{} {}", ran.stdout.trim(), ran.stderr.trim()).trim()
            ))
        })?
        .to_string();
    let mine = machines.this_fingerprint().await.map_err(PairError::Pair)?;
    let script = approve(&mine, APPROVE_SECONDS);
    let approving = ssh::run(
        dir,
        target,
        &Auth::Keys,
        &script,
        Duration::from_secs(u64::from(APPROVE_SECONDS) + 30),
    );
    let pairing = machines.pair(&link, name, || {});
    let (approved, paired) = tokio::join!(approving, pairing);
    match (paired, approved) {
        (Ok(machine), _) => Ok(machine),
        (Err(error), Ok(ran)) if scripts::read(&ran.stdout).1 => Err(PairError::Pair(error)),
        (Err(_), Ok(ran)) => Err(PairError::Machine(format!(
            "a máquina não recebeu o pedido deste Mac ({})",
            ran.stdout.trim()
        ))),
        (Err(error), Err(_)) => Err(PairError::Pair(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_macs_request_is_approved() {
        let script = approve("AB12 CD34", 90);
        assert!(script.contains(r#"grep -F '"fingerprint":"AB12 CD34"'"#));
        assert!(script.contains(r#"-d '{"approve":true}'"#));
        assert!(script.contains("while [ \"$i\" -lt 90 ]"));
        assert!(offer().contains("$base/offers"));
    }

    #[test]
    fn the_scripts_parse_in_sh() {
        use std::io::Write;
        for script in [offer(), approve("x'y", 5)] {
            let mut child = std::process::Command::new("sh")
                .arg("-n")
                .stdin(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(script.as_bytes())
                .unwrap();
            let out = child.wait_with_output().unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    /// The approvals list, as the machine's API answers it, picked apart
    /// the way the script does.
    #[test]
    fn the_id_is_read_from_the_matching_request_only() {
        let json = r#"{"approvals":[{"id":"other","deviceName":"Phone","platform":"ios","fingerprint":"ZZZZ","expiresAt":"x"},{"id":"mine","deviceName":"Mac","platform":"macos","fingerprint":"AB12 CD34","expiresAt":"y"}]}"#;
        let script = format!(
            "printf '%s' {} | tr '{{' '\\n' | grep -F {} | sed -n 's/.*\"id\":\"\\([^\"]*\\)\".*/\\1/p' | head -n1",
            quote(json),
            quote("\"fingerprint\":\"AB12 CD34\"")
        );
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(script)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "mine");
    }
}
