//! The machines `~/.ssh/config` names (Synara, Zed): suggested under the
//! address field, each resolved by `ssh -G` to the host and user it uses.
//! Only plain `Host` names: patterns (`*`, `?`, `!`) are not machines.

use serde::Serialize;

use super::ssh;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshHost {
    pub alias: String,
    pub host: String,
    pub port: u16,
    pub user: String,
}

/// The plain `Host` names of a config text, in order, once each.
pub fn aliases(config: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in config.lines() {
        let line = line.trim();
        let Some((key, rest)) = line.split_once(|c: char| c.is_whitespace() || c == '=') else {
            continue;
        };
        if !key.eq_ignore_ascii_case("host") {
            continue;
        }
        for name in rest.split_whitespace() {
            let name = name.trim_matches('"');
            if name.is_empty() || name.contains(['*', '?', '!']) || out.iter().any(|n| n == name) {
                continue;
            }
            out.push(name.to_string());
        }
    }
    out
}

/// The aliases of `~/.ssh/config`, resolved; none when there is no file.
pub async fn hosts() -> Vec<SshHost> {
    let Some(home) = std::env::var_os("HOME") else {
        return Vec::new();
    };
    let path = std::path::Path::new(&home).join(".ssh").join("config");
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut out = Vec::new();
    for alias in aliases(&text).into_iter().take(30) {
        if let Ok(target) = ssh::resolve(&alias, None, None).await {
            out.push(SshHost {
                alias,
                host: target.host,
                port: target.port,
                user: target.user,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_host_names_are_machines() {
        let config = "Host *\n  ServerAliveInterval 30\nHost srv-hostinger srv-staging\n  HostName 1.2.3.4\n\
                      host=box\nHost !bad *.corp\nMatch host x\nHost srv-hostinger\n";
        assert_eq!(aliases(config), ["srv-hostinger", "srv-staging", "box"]);
    }
}
