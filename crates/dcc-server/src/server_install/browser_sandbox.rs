//! Lets the machine's own browser run inside Chrome's sandbox. Ubuntu 23.10+
//! keeps unprivileged user namespaces from any program without an AppArmor
//! profile (`apparmor_restrict_unprivileged_userns`), and Chrome then will
//! not start sandboxed. Like T3 (`t3 browser setup`), a profile with
//! `userns` and nothing else, for the one browser DCC downloads into its
//! user's home; never `--no-sandbox`, since agents open outside sites.
//!
//! Needs root: written by the install's root step on a new machine
//! ([`super::scripts::user`]), and by "Liberar" for one installed before,
//! with the administrator's login once. Where the kernel has no such
//! restriction nothing is written.

use super::scripts::{quote, DONE};

/// Where the profile lives; the machine reads it to say whether it is done.
pub const PROFILE_PATH: &str = "/etc/apparmor.d/dcc-chrome-headless-shell";
/// The kernel switch Ubuntu turns on.
pub const RESTRICTION: &str = "/proc/sys/kernel/apparmor_restrict_unprivileged_userns";

/// The browser DCC runs, under `home` (`machine_browser_install` puts it
/// there), on x86_64 (`linux64`) and arm64 (`linux-arm64`).
pub fn binary_glob(home: &str) -> String {
    format!("{home}/.dcc/browser/*/chrome-headless-shell-linux*/chrome-headless-shell")
}

/// The profile for the browser under `home`: `userns` only, like Ubuntu's
/// own for Chrome and Chromium.
pub fn profile(home: &str) -> String {
    let binary = binary_glob(home);
    format!(
        r#"# Written by Dev Command Center: lets its headless browser use Chrome's sandbox.
abi <abi/4.0>,
include <tunables/global>

profile dcc-chrome-headless-shell {binary} flags=(unconfined) {{
  userns,

  include if exists <local/dcc-chrome-headless-shell>
}}
"#
    )
}

/// The steps, run in a subshell: `needed=0` where nothing is restricted,
/// `allowed=1` once the profile is loaded, `error=` with a code otherwise.
/// As root, or a user with sudo that asks no password. Every step checks
/// itself: `set -e` does not reach inside a subshell on the left of `||`.
fn body(user: &str) -> String {
    let user = quote(user);
    let profile = profile("$home");
    format!(
        r#"if [ "$(cat {RESTRICTION} 2>/dev/null || echo 0)" != "1" ]; then
  echo "needed=0"
  exit 0
fi
if [ "$(id -u)" = 0 ]; then
  as=""
elif sudo -n true 2>/dev/null; then
  as="sudo -n"
else
  echo "error=not-admin"
  exit 7
fi
parser=$(command -v apparmor_parser 2>/dev/null || true)
for path in /usr/sbin/apparmor_parser /sbin/apparmor_parser; do
  if [ -z "$parser" ] && [ -x "$path" ]; then parser=$path; fi
done
if [ -z "$parser" ]; then echo "error=no-apparmor"; exit 8; fi
home=$(getent passwd {user} | cut -d: -f6)
case "$home" in
  /*[!A-Za-z0-9._/-]*|'') echo "error=home"; exit 9 ;;
  /*) ;;
  *) echo "error=home"; exit 9 ;;
esac
$as tee {PROFILE_PATH} >/dev/null <<PROFILE || {{ echo "error=write"; exit 10; }}
{profile}PROFILE
$as "$parser" -r {PROFILE_PATH} || {{ echo "error=load"; exit 11; }}
echo "allowed=1"
"#
    )
}

/// "Liberar": the whole step, for the service user `user`.
pub fn allow(user: &str) -> String {
    format!("set -e\n(\n{}) || exit $?\necho {DONE}\n", body(user))
}

/// Inside the install's root step: a machine that cannot have it still
/// gets DCC (`browser=0`), and the page then offers "Liberar".
pub fn during_install(user: &str) -> String {
    format!("(\n{}) || echo \"browser=0\"\n", body(user))
}

/// What a step's `error=` means, in Portuguese.
pub fn reason(code: &str) -> &'static str {
    // Short: it is the line under "Navegador não liberado", one row wide.
    match code {
        "not-admin" => "O usuário não é administrador",
        "no-apparmor" => "Falta o apparmor_parser na máquina",
        "home" => "Não achei a pasta do usuário do DCC",
        "write" => "Não deu para gravar o perfil",
        "load" => "O AppArmor não carregou o perfil",
        _ => "A liberação parou no meio",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_profile_allows_only_our_browser_and_only_userns() {
        let text = profile("/home/dcc");
        assert!(text.contains(
            "profile dcc-chrome-headless-shell /home/dcc/.dcc/browser/*/chrome-headless-shell-linux*/chrome-headless-shell flags=(unconfined) {"
        ));
        let rules: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|line| line.ends_with(',') && !line.starts_with("abi"))
            .collect();
        assert_eq!(rules, ["userns,"]);
    }

    #[test]
    fn the_step_ends_with_its_mark_and_quotes_the_user() {
        let script = allow("dcc");
        assert!(script.starts_with("set -e\n"));
        assert!(script.trim_end().ends_with(DONE));
        assert!(script.contains("getent passwd 'dcc'"));
        assert!(script.contains("\"$parser\" -r /etc/apparmor.d/dcc-chrome-headless-shell"));
        assert!(!script.contains("--no-sandbox"));
        assert!(allow("x'; rm -rf /; '").contains(r"'x'\''; rm -rf /; '\'''"));
    }

    #[test]
    fn during_install_a_refusal_never_stops_the_install() {
        let part = during_install("dcc");
        assert!(part.trim_end().ends_with("|| echo \"browser=0\""));
        assert!(!part.contains(DONE));
    }

    /// Runs the step in `sh` against a fake machine: no restriction means
    /// nothing is written.
    #[test]
    fn nothing_is_written_where_the_kernel_does_not_restrict() {
        let script = allow("dcc").replace(RESTRICTION, "/nonexistent/dcc-restriction");
        let ran = std::process::Command::new("sh")
            .arg("-c")
            .arg(&script)
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&ran.stdout);
        assert!(ran.status.success(), "{out}");
        assert!(out.contains("needed=0"));
        assert!(out.contains(DONE));
        assert!(!out.contains("allowed=1"));
    }

    #[test]
    fn both_steps_are_valid_shell() {
        for script in [
            allow("dcc"),
            super::super::scripts::user("ssh-ed25519 AAAA dcc@mac"),
        ] {
            let ran = std::process::Command::new("sh")
                .args(["-n", "-c", &script])
                .output()
                .unwrap();
            assert!(
                ran.status.success(),
                "{}",
                String::from_utf8_lossy(&ran.stderr)
            );
        }
    }

    #[test]
    fn every_error_code_has_its_reason() {
        for code in ["not-admin", "no-apparmor", "home", "write", "load"] {
            assert_ne!(reason(code), reason("other"));
            assert!(reason(code).chars().count() <= 36, "{code} fits the row");
        }
    }
}
