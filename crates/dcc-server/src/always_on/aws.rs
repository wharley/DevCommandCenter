//! What an AWS command needs on this machine: the AWS CLI and its Session
//! Manager plugin, installed into `~/.dcc/tools/aws` without sudo from fixed
//! releases checked by their sha256, and what its errors mean.

use std::path::PathBuf;

use dcc_infra::always_on::aws_profile::Lasts;

use crate::machine_download::FETCH;

const CLI: &str = "https://awscli.amazonaws.com/awscli-exe-linux";
const CLI_VERSION: &str = "2.35.1";
const PLUGIN: &str = "https://s3.amazonaws.com/session-manager-downloads/plugin";
const PLUGIN_VERSION: &str = "1.2.896.0";
/// (`uname -m`, the CLI's sha256, the plugin's folder and sha256).
const RELEASES: [(&str, &str, &str, &str); 2] = [
    (
        "x86_64",
        "83aca401194f66335d40dead99002284c8ca592197254a508c58ff445f293770",
        "ubuntu_64bit",
        "53f51fcc67314a4bf85888a38a3967cd41f8d0f28a60a9469a63acf935ba713e",
    ),
    (
        "aarch64",
        "4784b9a4380fff5e45aa082907835a6e91cfee0caf1e136d90613f02f18df954",
        "ubuntu_arm64",
        "914eeca87b18b55356c58be197080f73742b3ca60d3823f0a45670dc9056aa9c",
    ),
];

pub const PROGRAMS: [&str; 2] = ["aws", "session-manager-plugin"];

fn bin_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join(".dcc/tools/aws/bin"))
}

/// Where the commands kept on find their programs: DCC's own after the
/// ones the person installed.
pub fn search_path() -> String {
    let path = dcc_providers::cli_search_path();
    match bin_dir() {
        Some(dir) => format!("{path}:{}", dir.display()),
        None => path,
    }
}

pub fn installed() -> bool {
    PROGRAMS.iter().all(|program| super::has_program(program))
}

pub fn installer() -> String {
    let arches: String = RELEASES
        .iter()
        .map(|(arch, cli, folder, plugin)| {
            format!("  {arch}) cli={cli}; folder={folder}; plugin={plugin} ;;\n")
        })
        .collect();
    format!(
        r#"set -euo pipefail
dir="$HOME/.dcc/tools/aws"
mkdir -p "$dir/bin"
cd "$dir"
exec 9>lock
flock 9
arch="$(uname -m)"
case "$arch" in
{arches}  *) echo "Processador sem suporte: $arch"; exit 1 ;;
esac
{FETCH}
rm -rf new
if ! ./bin/aws --version >/dev/null 2>&1; then
  fetch "{CLI}-$arch-{CLI_VERSION}.zip" "$cli" cli.zip
  mkdir new
  if command -v unzip >/dev/null 2>&1; then unzip -q cli.zip -d new
  elif command -v python3 >/dev/null 2>&1; then
    python3 -I -m zipfile -e cli.zip new
    chmod 755 new/aws/install new/aws/dist/aws new/aws/dist/aws_completer
  else echo "Falta um programa que abra .zip (unzip ou python3)"; exit 1; fi \
    || {{ rm -rf new; echo "Faltou espaço em disco"; exit 1; }}
  new/aws/install -i "$dir/cli" -b "$dir/bin" --update >/dev/null
  rm -rf new cli.zip
fi
if ! ./bin/session-manager-plugin --version >/dev/null 2>&1; then
  fetch "{PLUGIN}/{PLUGIN_VERSION}/$folder/session-manager-plugin.deb" "$plugin" plugin.deb
  mkdir new
  if command -v dpkg-deb >/dev/null 2>&1; then dpkg-deb -x plugin.deb new
  elif command -v ar >/dev/null 2>&1; then
    (cd new && ar x ../plugin.deb && tar -xf data.tar.*)
  else echo "Falta um programa que abra .deb (dpkg-deb ou ar)"; exit 1; fi
  install -m 755 new/usr/local/sessionmanagerplugin/bin/session-manager-plugin bin/
  rm -rf new plugin.deb
fi
./bin/aws --version >/dev/null 2>&1 && ./bin/session-manager-plugin --version >/dev/null 2>&1 \
  || {{ echo "Os programas da AWS não funcionaram nesta máquina"; exit 1; }}
"#
    )
}

/// What only the person can solve, read from what the command printed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Needs {
    SignIn {
        /// Never done on this machine, instead of expired.
        first: bool,
    },
    Key(&'static str),
}

pub const NO_ACCESS: &str = "Falta o acesso à AWS para religar.";

pub fn needs(output: &str, lasts: Option<Lasts>) -> Option<Needs> {
    let said = |any: &[&str]| any.iter().any(|text| output.contains(text));
    if said(&[
        "ExpiredToken",
        "RequestExpired",
        "Error loading SSO Token",
        "Error when retrieving token from sso",
        "The SSO session associated with this profile has expired",
        "Token has expired",
        "Your session has expired",
    ]) {
        return Some(if lasts == Some(Lasts::Temporary) {
            Needs::Key("Esta chave da AWS venceu. Mande outra para religar.")
        } else {
            Needs::SignIn {
                first: output.contains("does not exist"),
            }
        });
    }
    if said(&["AccessDenied", "is not authorized to perform"]) {
        return Some(Needs::Key(
            "A AWS recusou: esta chave não pode abrir o túnel.",
        ));
    }
    if said(&[
        "UnrecognizedClientException",
        "InvalidClientTokenId",
        "InvalidSignatureException",
        "SignatureDoesNotMatch",
        "security token included in the request is invalid",
        // What StartSession says of a key that is nobody's.
        "Server authentication failed",
    ]) {
        return Some(Needs::Key("A AWS não reconhece esta chave."));
    }
    if said(&["You must specify a region"]) {
        return Some(Needs::Key("Falta dizer a região da AWS."));
    }
    if said(&["Unable to locate credentials"])
        || (output.contains("The config profile (") && output.contains("could not be found"))
    {
        return Some(Needs::Key(NO_ACCESS));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_installer_checks_each_download_and_never_asks_for_sudo() {
        let script = installer();
        for (_, cli, _, plugin) in RELEASES {
            assert!(script.contains(cli) && script.contains(plugin));
        }
        assert!(!script.contains("sudo") && script.contains("flock 9"));
        let parsed = std::process::Command::new("bash")
            .args(["-n", "-c", &script])
            .output()
            .unwrap();
        assert!(
            parsed.status.success(),
            "{}",
            String::from_utf8_lossy(&parsed.stderr)
        );
    }

    #[test]
    fn an_error_says_whether_the_person_is_needed() {
        let expired = "An error occurred (ExpiredTokenException) when calling the StartSession";
        assert_eq!(
            needs(expired, Some(Lasts::SignIn)),
            Some(Needs::SignIn { first: false })
        );
        let never = "Error loading SSO Token: Token for org does not exist";
        assert_eq!(needs(never, None), Some(Needs::SignIn { first: true }));
        assert!(matches!(
            needs(expired, Some(Lasts::Temporary)),
            Some(Needs::Key(said)) if said.contains("venceu")
        ));
        assert!(matches!(
            needs("An error occurred (AccessDeniedException) when calling", None),
            Some(Needs::Key(said)) if said.contains("recusou")
        ));
        // As the VPS got it on 2026-12-21, with AWS's example key.
        let unknown = "aws: [ERROR]: An error occurred (403) when calling the StartSession \
                       operation: Server authentication failed: <UnauthorizedRequest>";
        assert!(matches!(
            needs(unknown, Some(Lasts::Key)),
            Some(Needs::Key(said)) if said.contains("não reconhece")
        ));
        assert_eq!(
            needs("Unable to locate credentials. You can configure", None),
            Some(Needs::Key(NO_ACCESS))
        );
        // The server on the other side comes back by itself: tried again.
        assert_eq!(
            needs("(TargetNotConnected) i-0abc is not connected.", None),
            None
        );
    }
}
