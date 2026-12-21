//! The shell scripts that install DCC on the machine, one per step, built
//! here and checked by tests; each ends by printing a mark, so a step that
//! stopped halfway is never taken for done.
//!
//! - [`user`]: as root, a user of its own (`dcc`) with this Mac's key and
//!   linger, and the browser's sandbox allowed (`browser_sandbox`); nothing
//!   runs as root after it (T3, Superset, Orca).
//! - [`engine`]: the engine of the app's version from the release, checked
//!   by its sha256, in `~/.dcc/runtime/<version>/` with `current` switched
//!   atomically (Zed, Emdash); never an older one over a newer.
//! - [`service`]: a systemd user service with `KillMode=process`, so a
//!   restart leaves the agents running (Superset's lesson), then waits for
//!   the API to answer.

/// The user DCC runs as when the machine was entered as root.
pub const SERVICE_USER: &str = "dcc";
/// Where the releases are.
pub const RELEASES: &str = "https://github.com/wharley/DevCommandCenter/releases";
pub const DONE: &str = "__DCC_STEP_DONE__";

/// A value inside single quotes for `sh`.
pub fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// As root: the `dcc` user with this Mac's key, and linger so its services
/// run with nobody logged in. Again on the same machine changes nothing.
pub fn user(public_key: &str) -> String {
    let user = SERVICE_USER;
    let key = quote(public_key);
    let browser = super::browser_sandbox::during_install(user);
    format!(
        r#"set -e
if ! id {user} >/dev/null 2>&1; then
  useradd -m -s /bin/bash {user}
  echo "created=1"
fi
home=$(getent passwd {user} | cut -d: -f6)
install -d -m 700 -o {user} -g {user} "$home/.ssh"
touch "$home/.ssh/authorized_keys"
grep -qxF {key} "$home/.ssh/authorized_keys" || echo {key} >> "$home/.ssh/authorized_keys"
chown {user}:{user} "$home/.ssh/authorized_keys"
chmod 600 "$home/.ssh/authorized_keys"
loginctl enable-linger {user}
{browser}echo {DONE}
"#
    )
}

/// As a normal user who entered with a password: this Mac's key for the
/// next times, and linger for themself (allowed by default on systemd).
pub fn own_key(public_key: &str) -> String {
    let key = quote(public_key);
    format!(
        r#"set -e
install -d -m 700 "$HOME/.ssh"
touch "$HOME/.ssh/authorized_keys"
chmod 600 "$HOME/.ssh/authorized_keys"
grep -qxF {key} "$HOME/.ssh/authorized_keys" || echo {key} >> "$HOME/.ssh/authorized_keys"
loginctl enable-linger "$(id -un)" 2>/dev/null || echo "linger=0"
echo {DONE}
"#
    )
}

/// The engine of `version` for `os`/`arch` (as `probe::target` names
/// them); the release's latest when that version was never published (a
/// build made on this Mac). Prints `version=<installed>`.
pub fn engine(version: &str, os: &str, arch: &str) -> String {
    let version = quote(version);
    format!(
        r#"set -e
want={version}
dir="$HOME/.dcc/runtime"
mkdir -p "$dir"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
asset() {{ echo "dcc-engine_$1_{os}_{arch}.tar.gz"; }}
if ! curl -fsSL -o engine.tar.gz "{RELEASES}/download/v$want/$(asset "$want")"; then
  latest=$(curl -fsSLI -o /dev/null -w '%{{url_effective}}' "{RELEASES}/latest" | sed 's|.*/tag/v||')
  [ -n "$latest" ] || {{ echo "error=no-release"; exit 3; }}
  want=$latest
  curl -fsSL -o engine.tar.gz "{RELEASES}/download/v$want/$(asset "$want")"
fi
curl -fsSL -o engine.sha256 "{RELEASES}/download/v$want/$(asset "$want").sha256"
expected=$(cut -d' ' -f1 engine.sha256)
actual=$(sha256sum engine.tar.gz 2>/dev/null | cut -d' ' -f1 || shasum -a 256 engine.tar.gz | cut -d' ' -f1)
[ "$expected" = "$actual" ] || {{ echo "error=checksum"; exit 4; }}
current=$(readlink "$dir/current" 2>/dev/null || true)
if [ -n "$current" ] && [ "$(printf '%s\n%s\n' "$current" "$want" | sort -V | tail -n1)" != "$want" ]; then
  echo "kept=$current"
  want=$current
elif [ ! -x "$dir/$want/dcc" ]; then
  rm -rf "$dir/$want.part"
  mkdir -p "$dir/$want.part"
  tar xzf engine.tar.gz -C "$dir/$want.part"
  rm -rf "$dir/$want"
  mv "$dir/$want.part" "$dir/$want"
fi
ln -sfn "$want" "$dir/current.part"
mv -fT "$dir/current.part" "$dir/current" 2>/dev/null || {{ rm -f "$dir/current"; mv "$dir/current.part" "$dir/current"; }}
echo "version=$want"
echo {DONE}
"#
    )
}

/// The user service, with the person's time zone; restarts it on the
/// installed engine and waits up to 30 s for the API. Prints `port=`.
pub fn service(time_zone: Option<&str>) -> String {
    let tz = time_zone
        .filter(|zone| {
            !zone.is_empty()
                && zone
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "/_-+".contains(c))
        })
        .map(|zone| format!("Environment=TZ={zone}\n"))
        .unwrap_or_default();
    format!(
        r#"set -e
export XDG_RUNTIME_DIR="/run/user/$(id -u)"
mkdir -p "$HOME/.config/systemd/user"
cat > "$HOME/.config/systemd/user/dcc.service" <<'UNIT'
[Unit]
Description=Dev Command Center
After=network-online.target

[Service]
ExecStart=%h/.dcc/runtime/current/dcc serve
Restart=on-failure
RestartSec=5
KillMode=process
UMask=0022
{tz}
[Install]
WantedBy=default.target
UNIT
# Ubuntu's user umask (002) made these writable by the group, and DCC
# refuses a data folder others can write to.
for path in "$HOME/.local" "$HOME/.local/share" "$HOME/.local/share/com.devcommandcenter.app" "$HOME/.dcc"; do
  [ -e "$path" ] && chmod -R go-w "$path"
done
systemctl --user daemon-reload
systemctl --user enable dcc.service >/dev/null 2>&1
systemctl --user restart dcc.service
port=$(grep -o '"port": *[0-9]*' "$HOME/.dcc/http-config.json" 2>/dev/null | grep -o '[0-9]*$' || true)
for _ in $(seq 1 30); do
  [ -n "$port" ] || port=$(grep -o '"port": *[0-9]*' "$HOME/.dcc/http-config.json" 2>/dev/null | grep -o '[0-9]*$' || true)
  code=$(curl -s -o /dev/null -m 2 -w '%{{http_code}}' "http://127.0.0.1:${{port:-9876}}/" || true)
  if [ -n "$code" ] && [ "$code" != "000" ]; then
    echo "port=${{port:-9876}}"
    echo {DONE}
    exit 0
  fi
  sleep 1
done
echo "error=no-answer"
systemctl --user is-active dcc.service || true
journalctl --user -u dcc.service -n 20 --no-pager 2>/dev/null || true
exit 5
"#
    )
}

/// The `key=value` lines a step printed, and whether it reached its end.
pub fn read(output: &str) -> (Vec<(String, String)>, bool) {
    let done = output.lines().any(|line| line.trim() == DONE);
    let values = output
        .lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(key, _)| {
            !key.is_empty() && key.chars().all(|c| c.is_ascii_lowercase() || c == '_')
        })
        .map(|(key, value)| (key.to_string(), value.trim().to_string()))
        .collect();
    (values, done)
}

/// The value a step printed under `key`.
pub fn value<'a>(values: &'a [(String, String)], key: &str) -> Option<&'a str> {
    values
        .iter()
        .rev()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_reach_the_shell_quoted() {
        assert_eq!(quote("a b"), "'a b'");
        assert_eq!(quote("it's"), r"'it'\''s'");
        let script = user("ssh-ed25519 AAAA dcc@mac");
        assert!(script.contains("grep -qxF 'ssh-ed25519 AAAA dcc@mac'"));
        assert!(script.contains("loginctl enable-linger dcc"));
        assert!(script.trim_end().ends_with(DONE));
        assert!(script.contains("dcc-chrome-headless-shell"));
        assert!(script.contains("|| echo \"browser=0\""));
    }

    #[test]
    fn the_engine_is_checked_and_never_goes_back() {
        let script = engine("0.3.25", "linux", "x86_64");
        assert!(script.contains("want='0.3.25'"));
        assert!(script.contains("dcc-engine_$1_linux_x86_64.tar.gz"));
        assert!(script.contains("error=checksum"));
        assert!(
            script.contains("sort -V"),
            "an older one never replaces a newer"
        );
        assert!(script.contains("mv -fT \"$dir/current.part\" \"$dir/current\""));
    }

    #[test]
    fn the_service_keeps_agents_alive_and_takes_only_a_sane_time_zone() {
        let script = service(Some("America/Sao_Paulo"));
        assert!(script.contains("KillMode=process"));
        assert!(
            script.contains("UMask=0022"),
            "a data folder others can write is refused"
        );
        assert!(script.contains("Environment=TZ=America/Sao_Paulo"));
        assert!(script.contains("ExecStart=%h/.dcc/runtime/current/dcc serve"));
        assert!(!service(Some("x; rm -rf /")).contains("Environment=TZ"));
        assert!(!service(None).contains("Environment=TZ"));
    }

    #[test]
    fn a_step_is_done_only_when_it_printed_its_end() {
        let (values, done) = read("motd=ignored\nversion=0.3.24\nport=9876\n__DCC_STEP_DONE__\n");
        assert!(done);
        assert_eq!(value(&values, "version"), Some("0.3.24"));
        assert_eq!(value(&values, "port"), Some("9876"));
        let (values, done) = read("error=checksum\n");
        assert!(!done);
        assert_eq!(value(&values, "error"), Some("checksum"));
        // A line of the log that happens to hold "=" with spaces or capitals
        // is not a value.
        let (values, _) = read("Dec 15 dcc[1]: Started X=1\n");
        assert!(values.is_empty());
    }

    /// Every script is valid `sh`, whatever went into it.
    #[test]
    fn every_script_parses_in_sh() {
        use std::io::Write;
        for script in [
            user("ssh-ed25519 AAAA it's"),
            own_key("ssh-ed25519 AAAA"),
            engine("0.3.25", "linux", "x86_64"),
            service(Some("America/Sao_Paulo")),
            super::super::probe::SCRIPT.to_string(),
        ] {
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
                "{}\n{script}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
}
