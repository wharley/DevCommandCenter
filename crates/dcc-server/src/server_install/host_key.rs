//! The machine's host key, checked before anything is typed: `ssh-keyscan`
//! reads it, the person confirms its fingerprint the first time, and DCC
//! keeps it in its own `known_hosts` (`~/.dcc/ssh/known_hosts`), so a key
//! that changes later is refused, not trusted again quietly (the mockup's
//! "É esta a máquina?" and "A chave mudou").

use std::path::Path;

use base64::Engine;
use sha2::{Digest, Sha256};

/// One key the machine offered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostKey {
    /// `ssh-ed25519`, `ecdsa-sha2-nistp256`, `ssh-rsa`.
    pub kind: String,
    /// The key itself, base64, as `known_hosts` holds it.
    pub blob: String,
    /// `SHA256:…`, as `ssh-keygen -l` and the hosting panels show it.
    pub fingerprint: String,
}

/// What the kept keys say of the ones the machine offered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trust {
    /// A kept key matches: go on.
    Known,
    /// Never seen: ask with this key's fingerprint.
    Unknown(HostKey),
    /// Seen with another key: refuse unless the person trusts the new one.
    Changed { before: String, now: HostKey },
}

/// The fingerprint of a base64 key, as OpenSSH prints it.
pub fn fingerprint(blob: &str) -> Option<String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(blob.trim())
        .ok()?;
    let digest = Sha256::digest(&bytes);
    Some(format!(
        "SHA256:{}",
        base64::engine::general_purpose::STANDARD_NO_PAD.encode(digest)
    ))
}

/// How `known_hosts` names a machine: bare on port 22, `[host]:port` else.
pub fn host_pattern(host: &str, port: u16) -> String {
    if port == 22 {
        host.to_string()
    } else {
        format!("[{host}]:{port}")
    }
}

/// The keys in `ssh-keyscan`'s output (comments and noise skipped), the
/// strongest kind first.
pub fn parse_scan(output: &str) -> Vec<HostKey> {
    let mut keys: Vec<HostKey> = output
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let _host = parts.next()?;
            let kind = parts.next()?.to_string();
            let blob = parts.next()?.to_string();
            let fingerprint = fingerprint(&blob)?;
            Some(HostKey {
                kind,
                blob,
                fingerprint,
            })
        })
        .collect();
    keys.sort_by_key(|key| rank(&key.kind));
    keys.dedup();
    keys
}

fn rank(kind: &str) -> u8 {
    match kind {
        "ssh-ed25519" => 0,
        kind if kind.starts_with("ecdsa") => 1,
        _ => 2,
    }
}

/// The kept keys for this machine, from a `known_hosts` text.
fn kept<'a>(known_hosts: &'a str, pattern: &str) -> Vec<(&'a str, &'a str)> {
    known_hosts
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let hosts = parts.next()?;
            let kind = parts.next()?;
            let blob = parts.next()?;
            hosts
                .split(',')
                .any(|host| host == pattern)
                .then_some((kind, blob))
        })
        .collect()
}

/// Checks the offered keys against the kept ones.
pub fn check(known_hosts: &str, host: &str, port: u16, offered: &[HostKey]) -> Option<Trust> {
    let pattern = host_pattern(host, port);
    let kept = kept(known_hosts, &pattern);
    let first = offered.first()?.clone();
    if offered.iter().any(|key| {
        kept.iter()
            .any(|(kind, blob)| *kind == key.kind && *blob == key.blob)
    }) {
        return Some(Trust::Known);
    }
    Some(match kept.first() {
        None => Trust::Unknown(first),
        Some((_, blob)) => Trust::Changed {
            before: fingerprint(blob).unwrap_or_default(),
            now: first,
        },
    })
}

/// The `known_hosts` text with this machine's lines replaced by `key`.
pub fn trusted(known_hosts: &str, host: &str, port: u16, key: &HostKey) -> String {
    let pattern = host_pattern(host, port);
    let mut out: Vec<String> = known_hosts
        .lines()
        .filter(|line| {
            line.split_whitespace()
                .next()
                .is_none_or(|hosts| !hosts.split(',').any(|host| host == pattern))
        })
        .map(str::to_string)
        .collect();
    out.push(format!("{pattern} {} {}", key.kind, key.blob));
    out.join("\n") + "\n"
}

/// Keeps `key` for this machine in the file (created 0600).
pub fn trust(path: &Path, host: &str, port: u16, key: &HostKey) -> std::io::Result<()> {
    let current = std::fs::read_to_string(path).unwrap_or_default();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, trusted(&current, host, port, key))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real key; `ssh-keygen -lf` prints the fingerprint below for it.
    const ED: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIBn1AFX20016+m4+m+wOqhXJo8csIZS1vZGvomAqvHG8";
    const ED_FINGERPRINT: &str = "SHA256:oJtHmvIi8f+z+D4kBTB2vdrXCWza8l+6VEzxI2xO31c";
    const RSA: &str = "AAAAB3NzaC1yc2EAAAADAQABAAABAQDQ";

    fn key(kind: &str, blob: &str) -> HostKey {
        HostKey {
            kind: kind.into(),
            blob: blob.into(),
            fingerprint: fingerprint(blob).unwrap(),
        }
    }

    #[test]
    fn a_scan_keeps_the_keys_strongest_first_and_skips_its_comments() {
        let scan = format!(
            "# 189.24.2.232:22 SSH-2.0-OpenSSH_9.9\n\
             189.24.2.232 ssh-rsa {RSA}\n\
             189.24.2.232 ssh-ed25519 {ED}\n\
             garbage\n"
        );
        let keys = parse_scan(&scan);
        assert_eq!(
            keys.iter().map(|key| key.kind.as_str()).collect::<Vec<_>>(),
            ["ssh-ed25519", "ssh-rsa"]
        );
        assert_eq!(keys[0].fingerprint, ED_FINGERPRINT, "as OpenSSH prints it");
    }

    #[test]
    fn a_new_machine_is_asked_about_a_kept_one_goes_on_a_changed_one_is_refused() {
        let ed = key("ssh-ed25519", ED);
        assert_eq!(
            check("", "189.24.2.232", 22, std::slice::from_ref(&ed)),
            Some(Trust::Unknown(ed.clone()))
        );
        let kept = trusted("", "189.24.2.232", 22, &ed);
        assert_eq!(kept, format!("189.24.2.232 ssh-ed25519 {ED}\n"));
        assert_eq!(
            check(&kept, "189.24.2.232", 22, std::slice::from_ref(&ed)),
            Some(Trust::Known)
        );
        // Another port is another machine.
        assert!(matches!(
            check(&kept, "189.24.2.232", 2222, std::slice::from_ref(&ed)),
            Some(Trust::Unknown(_))
        ));
        let other = key("ssh-rsa", RSA);
        assert_eq!(
            check(&kept, "189.24.2.232", 22, std::slice::from_ref(&other)),
            Some(Trust::Changed {
                before: ed.fingerprint.clone(),
                now: other.clone()
            })
        );
        // Trusting the new key replaces the old line, others stay.
        let both = format!("{kept}10.0.0.4 ssh-rsa {RSA}\n");
        let after = trusted(&both, "189.24.2.232", 22, &other);
        assert_eq!(
            after,
            format!("10.0.0.4 ssh-rsa {RSA}\n189.24.2.232 ssh-rsa {RSA}\n")
        );
        assert_eq!(host_pattern("h", 2222), "[h]:2222");
    }
}
