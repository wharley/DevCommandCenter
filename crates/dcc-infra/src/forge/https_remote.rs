//! A remote as another computer reaches it. A project cloned here over SSH
//! uses this computer's key, and maybe a name only its `~/.ssh/config`
//! knows; a machine has neither, but reaches the same repository over HTTPS
//! with the account signed in there.

use std::time::Duration;

use crate::process::run_command_with_timeout;

/// GitHub and GitLab serve SSH on port 443 from these, which answer no HTTPS.
const SSH_ONLY_HOSTS: [(&str, &str); 2] = [
    ("ssh.github.com", "github.com"),
    ("altssh.gitlab.com", "gitlab.com"),
];

struct SshRemote<'a> {
    /// `ssh://` or nothing (`user@host:path`).
    scheme: &'a str,
    user: &'a str,
    host: &'a str,
    /// `:port/path`, `/path` or `:path`, as it was written.
    rest: &'a str,
}

fn ssh_remote(url: &str) -> Option<SshRemote<'_>> {
    let url = url.trim();
    let (scheme, body) = match url.strip_prefix("ssh://") {
        Some(body) => ("ssh://", body),
        None if url.contains("://") => return None,
        None => ("", url),
    };
    let end = body.find(if scheme.is_empty() { ":" } else { "/" })?;
    let end = match (scheme.is_empty(), body[..end].rfind(':')) {
        // `ssh://git@host:2222/…`; the port belongs to the rest.
        (false, Some(port)) => port,
        _ => end,
    };
    let (authority, rest) = body.split_at(end);
    let (user, host) = match authority.rsplit_once('@') {
        Some((user, host)) => (user, host),
        None => ("", authority),
    };
    // `./folder:x` and `C:\folder` are paths, not hosts.
    let plain = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        && !host.starts_with('-')
        && !(scheme.is_empty() && user.is_empty() && host.len() == 1);
    plain.then_some(SshRemote {
        scheme,
        user,
        host,
        rest,
    })
}

/// The HTTPS address of an SSH remote; `None` when it is not one. The SSH
/// port says nothing about the web one, so it goes away.
pub fn https_address(url: &str) -> Option<String> {
    let remote = ssh_remote(url)?;
    let path = if remote.scheme.is_empty() {
        &remote.rest[1..]
    } else {
        remote.rest.split_once('/')?.1
    };
    let path = path.trim_matches('/');
    if path.is_empty() || path.starts_with('~') {
        return None;
    }
    let host = remote.host.to_ascii_lowercase();
    let host = SSH_ONLY_HOSTS
        .iter()
        .find(|(ssh, _)| *ssh == host)
        .map_or(host.as_str(), |(_, web)| web);
    Some(format!("https://{host}/{path}"))
}

/// The remote with the name `~/.ssh/config` gave its host replaced by the
/// real one (`git@trabalho:acme/app.git`).
pub fn without_ssh_alias(url: &str) -> String {
    without_alias(url, real_ssh_host)
}

fn without_alias(url: &str, real_host: impl Fn(&str) -> Option<String>) -> String {
    let Some(remote) = ssh_remote(url) else {
        return url.trim().to_string();
    };
    match real_host(remote.host) {
        // A name that points at an address is still the name of the server.
        Some(real) if real != remote.host && real.parse::<std::net::IpAddr>().is_err() => {
            let at = if remote.user.is_empty() { "" } else { "@" };
            format!("{}{}{at}{real}{}", remote.scheme, remote.user, remote.rest)
        }
        _ => url.trim().to_string(),
    }
}

/// `ssh -G` only reads the configuration: nothing is connected.
fn real_ssh_host(host: &str) -> Option<String> {
    let output = run_command_with_timeout(
        "ssh",
        |command| {
            command.args(["-G", host]);
        },
        Duration::from_secs(5),
    )
    .ok()?;
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("hostname "))
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ssh_remote_becomes_https() {
        for (ssh, https) in [
            (
                "git@github.com:acme/app.git",
                "https://github.com/acme/app.git",
            ),
            ("github.com:acme/app", "https://github.com/acme/app"),
            (
                "ssh://git@gitlab.acme.com:2222/time/sub/app.git",
                "https://gitlab.acme.com/time/sub/app.git",
            ),
            (
                "ssh://git@ssh.github.com:443/acme/app.git",
                "https://github.com/acme/app.git",
            ),
            (
                "git@altssh.gitlab.com:acme/app.git",
                "https://gitlab.com/acme/app.git",
            ),
        ] {
            assert_eq!(https_address(ssh).as_deref(), Some(https), "{ssh}");
        }
    }

    #[test]
    fn what_is_not_ssh_stays_as_it_is() {
        for url in [
            "https://github.com/acme/app.git",
            "http://localhost:3000/acme/app.git",
            "/Users/ana/app",
            "../app",
            "C:\\projetos\\app",
            "ssh://git@github.com",
            "",
        ] {
            assert_eq!(https_address(url), None, "{url}");
        }
    }

    #[test]
    fn a_name_of_the_ssh_config_gives_way_to_the_real_host() {
        let real = |host: &str| match host {
            "trabalho" => Some("github.com".to_string()),
            "interno" => Some("10.0.0.7".to_string()),
            other => Some(other.to_string()),
        };
        assert_eq!(
            without_alias("git@trabalho:acme/app.git", real),
            "git@github.com:acme/app.git"
        );
        assert_eq!(
            without_alias("ssh://git@trabalho:22/acme/app.git", real),
            "ssh://git@github.com:22/acme/app.git"
        );
        for same in [
            "git@interno:acme/app.git",
            "git@github.com:acme/app.git",
            "https://github.com/acme/app.git",
        ] {
            assert_eq!(without_alias(same, real), same);
        }
    }
}
