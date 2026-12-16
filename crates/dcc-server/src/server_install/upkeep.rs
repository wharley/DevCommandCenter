//! Keeping DCC on a machine this Mac installed (E6), over its SSH route:
//!
//! - [`update`]: the engine of a version into its own slot
//!   (`~/.dcc/runtime/<version>/`, Zed/Emdash), the database copied aside
//!   (`~/.dcc/snapshots/<old>/`), `current` switched and the service
//!   restarted; when the new one does not answer in 40 s, `current` goes
//!   back, the copy is put back and the old one starts again. The old slot
//!   stays as `previous`.
//! - [`rollback`]: back to `previous` the same way.
//! - [`uninstall`]: the service, its agents' slice and the engines go; the
//!   data, the projects and the agents' logins stay.
//!
//! A new version replaces the daemon that runs the agents, so the app asks
//! for this only while no task is running there.

use super::scripts::{quote, DONE, RELEASES};

/// What the scripts share: the folders, the data, the service's wait.
fn common() -> String {
    COMMON.to_string()
}

const COMMON: &str = r#"export XDG_RUNTIME_DIR="/run/user/$(id -u)"
command -v systemctl >/dev/null 2>&1 || { echo "error=unsupported"; exit 6; }
dir="$HOME/.dcc/runtime"
snaps="$HOME/.dcc/snapshots"
data="$HOME/.local/share/com.devcommandcenter.app"
answers() {
  port=$(grep -o '"port": *[0-9]*' "$HOME/.dcc/http-config.json" 2>/dev/null | grep -o '[0-9]*$' || true)
  for _ in $(seq 1 40); do
    code=$(curl -s -o /dev/null -m 2 -w '%{http_code}' "http://127.0.0.1:${port:-9876}/" || true)
    [ -n "$code" ] && [ "$code" != "000" ] && return 0
    sleep 1
  done
  return 1
}
save_data() {
  rm -rf "$snaps/$1"
  mkdir -p "$snaps/$1"
  for f in database.sqlite database.sqlite-wal database.sqlite-shm; do
    [ -f "$data/$f" ] && cp -p "$data/$f" "$snaps/$1/"
  done
  return 0
}
put_back_data() {
  [ -f "$snaps/$1/database.sqlite" ] || return 0
  rm -f "$data/database.sqlite-wal" "$data/database.sqlite-shm"
  cp -p "$snaps/$1"/database.sqlite* "$data/"
}
point() {
  ln -sfn "$2" "$dir/$1.part"
  mv -fT "$dir/$1.part" "$dir/$1" 2>/dev/null || { rm -f "$dir/$1"; mv "$dir/$1.part" "$dir/$1"; }
}
switch_to() {
  from=$1; to=$2
  systemctl --user stop dcc.service
  save_data "$from"
  point current "$to"
  systemctl --user start dcc.service
  if answers; then
    point previous "$from"
    echo "version=$to"
    return 0
  fi
  systemctl --user stop dcc.service
  point current "$from"
  put_back_data "$from"
  systemctl --user start dcc.service
  echo "error=rolled-back"
  return 7
}
"#;

/// The engine of `version` (the release's latest when that one was never
/// published), installed and switched to. Prints `version=`.
pub fn update(version: &str) -> String {
    let version = quote(version);
    let common = common();
    format!(
        r#"set -e
{common}
case "$(uname -m)" in x86_64|amd64) arch=x86_64 ;; aarch64|arm64) arch=aarch64 ;; *) echo "error=arch"; exit 3 ;; esac
want={version}
current=$(readlink "$dir/current" 2>/dev/null || true)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
asset() {{ echo "dcc-engine_$1_linux_$arch.tar.gz"; }}
if ! curl -fsSL -o engine.tar.gz "{RELEASES}/download/v$want/$(asset "$want")"; then
  latest=$(curl -fsSLI -o /dev/null -w '%{{url_effective}}' "{RELEASES}/latest" | sed 's|.*/tag/v||')
  [ -n "$latest" ] || {{ echo "error=no-release"; exit 3; }}
  want=$latest
  curl -fsSL -o engine.tar.gz "{RELEASES}/download/v$want/$(asset "$want")"
fi
if [ "$want" = "$current" ]; then
  echo "version=$want"
  echo {DONE}
  exit 0
fi
curl -fsSL -o engine.sha256 "{RELEASES}/download/v$want/$(asset "$want").sha256"
expected=$(cut -d' ' -f1 engine.sha256)
actual=$(sha256sum engine.tar.gz | cut -d' ' -f1)
[ "$expected" = "$actual" ] || {{ echo "error=checksum"; exit 4; }}
if [ ! -x "$dir/$want/dcc" ]; then
  rm -rf "$dir/$want.part"
  mkdir -p "$dir/$want.part"
  tar xzf engine.tar.gz -C "$dir/$want.part"
  rm -rf "$dir/$want"
  mv "$dir/$want.part" "$dir/$want"
fi
set +e
switch_to "$current" "$want" || exit $?
echo {DONE}
"#
    )
}

/// Back to the slot that was running before the last update.
pub fn rollback() -> String {
    let common = common();
    format!(
        r#"set -e
{common}
current=$(readlink "$dir/current" 2>/dev/null || true)
previous=$(readlink "$dir/previous" 2>/dev/null || true)
[ -n "$previous" ] && [ -x "$dir/$previous/dcc" ] || {{ echo "error=no-previous"; exit 3; }}
set +e
switch_to "$current" "$previous" || exit $?
echo {DONE}
"#
    )
}

/// The slots there: `current=` and `previous=`.
pub fn slots() -> String {
    format!(
        r#"dir="$HOME/.dcc/runtime"
echo "current=$(readlink "$dir/current" 2>/dev/null || true)"
previous=$(readlink "$dir/previous" 2>/dev/null || true)
[ -n "$previous" ] && [ -x "$dir/$previous/dcc" ] && echo "previous=$previous"
echo {DONE}
"#
    )
}

/// DCC leaves the machine; its data, projects and logins stay.
pub fn uninstall() -> String {
    format!(
        r#"export XDG_RUNTIME_DIR="/run/user/$(id -u)"
systemctl --user disable --now dcc.service >/dev/null 2>&1 || true
systemctl --user stop app-dcc-agents.slice >/dev/null 2>&1 || true
rm -f "$HOME/.config/systemd/user/dcc.service"
systemctl --user daemon-reload >/dev/null 2>&1 || true
rm -rf "$HOME/.dcc/runtime" "$HOME/.dcc/snapshots"
echo {DONE}
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_upkeep_script_parses_in_sh() {
        use std::io::Write;
        for script in [update("0.3.26"), rollback(), slots(), uninstall()] {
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

    #[test]
    fn an_update_keeps_the_data_and_goes_back_when_the_new_one_is_silent() {
        let script = update("0.3.26");
        assert!(script.contains("want='0.3.26'"));
        assert!(script.contains(r#"save_data "$from""#));
        assert!(script.contains(r#"put_back_data "$from""#));
        assert!(script.contains("error=rolled-back"));
        assert!(script.contains("[ \"$expected\" = \"$actual\" ]"));
        // The agents' logins and the projects are never touched.
        assert!(!uninstall().contains(".claude"));
        assert!(!uninstall().contains("projetos"));
        assert!(!uninstall().contains(".local/share"));
    }

    /// The slot switch, run for real in a folder: `current` moves, the
    /// data is copied aside and put back when the new one never answers.
    #[test]
    fn a_silent_new_version_puts_everything_back() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        std::fs::create_dir_all(h.join(".dcc/runtime/0.3.24")).unwrap();
        std::fs::create_dir_all(h.join(".dcc/runtime/0.3.26")).unwrap();
        std::os::unix::fs::symlink("0.3.24", h.join(".dcc/runtime/current")).unwrap();
        let data = h.join(".local/share/com.devcommandcenter.app");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("database.sqlite"), "old").unwrap();
        let bin = h.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        // A systemctl that writes over the data on start (as a migration
        // would) and a curl that never reaches the API.
        let fake = |name: &str, body: &str| {
            let path = bin.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        fake(
            "systemctl",
            r#"[ "$2" = start ] && [ "$(readlink "$HOME/.dcc/runtime/current")" = 0.3.26 ] && echo new > "$HOME/.local/share/com.devcommandcenter.app/database.sqlite"; exit 0"#,
        );
        fake("curl", "echo 000");
        fake("sleep", "exit 0");
        let script = format!("{}\nswitch_to 0.3.24 0.3.26; echo \"code=$?\"", common());
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(script)
            .env("HOME", h)
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("error=rolled-back"), "{text}");
        assert!(text.contains("code=7"), "{text}");
        let current = std::fs::read_link(h.join(".dcc/runtime/current")).unwrap();
        assert_eq!(current.to_string_lossy(), "0.3.24");
        assert_eq!(
            std::fs::read_to_string(data.join("database.sqlite")).unwrap(),
            "old"
        );
    }
}
