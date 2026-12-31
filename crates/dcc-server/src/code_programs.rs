//! `gh` and `glab` for signing in to code accounts, installed by DCC itself
//! where they are missing (or where `glab` is too old for the one-time
//! code): the makers' own releases, each checked by its sha256, in
//! `~/.dcc/tools/forge`, without sudo. Ubuntu's own `glab` stays at 1.53.

use dcc_infra::forge::{cli_copy, forget_cli_binary};
use serde::Serialize;

use crate::machine_download::FETCH;

const GH: &str = "2.108.0";
const GLAB: &str = "1.141.0";

/// (system and processor, what `gh` calls it, sha256, what `glab` calls
/// it, sha256).
const RELEASES: [(&str, &str, &str, &str, &str); 4] = [
    (
        "Linux-x86_64",
        "linux_amd64.tar.gz",
        "09e70fd99387e52be0194131aafbac111d3404970ccc0a936f77654bba5f691e",
        "linux_amd64.tar.gz",
        "0147da1669cc0833533cc31d444294a9cac14577637eb181a327383c7a063893",
    ),
    (
        "Linux-aarch64",
        "linux_arm64.tar.gz",
        "46bb1b078dc84ce817b6a14dc1eeb3e1d7c7e6c16f61a84b73ed8a2f4466df02",
        "linux_arm64.tar.gz",
        "0ecd71faac5a744fbf0abd35224d2bda3a008f6211effd7190020c1f461d0e5e",
    ),
    (
        "Darwin-arm64",
        "macOS_arm64.zip",
        "1d64e18a3b08c9c22109179b4c7e71efee59851afdcf36a67f0dbedbb77dc509",
        "darwin_arm64.tar.gz",
        "e2329708f9879a893ade8c74f77c5ad016f3699d8a10832d6d2cfe368c276a01",
    ),
    (
        "Darwin-x86_64",
        "macOS_amd64.zip",
        "6cbee34b495083414c5d24539741b1cd0628ac96f8ee1007ca205f1a4a3f50c4",
        "darwin_amd64.tar.gz",
        "d8b08fddac6a0e5b64af8a850fdc48bf02c770eb5ab2a1bbaea35e4b55735fb4",
    ),
];

/// "Programas do GitHub e do GitLab" in "Preparar a máquina".
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum ProgramsStep {
    Missing,
    Waiting,
    Installing,
    Installed,
    Failed { message: String },
}

/// What the desktop shows: what is there says it is installed, the queue
/// says the rest.
pub fn shown(step: Option<&ProgramsStep>) -> ProgramsStep {
    match step {
        Some(step @ (ProgramsStep::Waiting | ProgramsStep::Installing)) => step.clone(),
        _ if both_serve() => ProgramsStep::Installed,
        Some(step @ ProgramsStep::Failed { .. }) => step.clone(),
        _ => ProgramsStep::Missing,
    }
}

/// Asked at every reading of the preparation: once they serve, they do.
fn both_serve() -> bool {
    static SERVE: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    if SERVE.get().is_some() {
        return true;
    }
    let serve = cli_copy::serves("gh") && cli_copy::serves("glab");
    if serve {
        let _ = SERVE.set(());
    }
    serve
}

/// Makes sure `gh` or `glab` can sign in from here, installing it when it
/// cannot. Two asked at once wait for one another.
pub async fn ensure(program: &'static str) -> Result<(), String> {
    ensure_that(program, move || cli_copy::serves(program)).await
}

/// The same for a `gh` that sends files with a comment.
pub async fn ensure_gh_sends_files() -> Result<(), String> {
    ensure_that("gh", cli_copy::sends_files).await
}

async fn ensure_that(
    program: &'static str,
    serves: impl Fn() -> bool + Copy + Send + 'static,
) -> Result<(), String> {
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ONE.lock().await;
    if tokio::task::spawn_blocking(serves).await.unwrap_or(false) {
        return Ok(());
    }
    crate::machine_prepare::run_installer(&installer(program)).await?;
    forget_cli_binary(program);
    if tokio::task::spawn_blocking(serves).await.unwrap_or(false) {
        Ok(())
    } else {
        Err(format!(
            "O {program} instalado não funcionou nesta máquina."
        ))
    }
}

pub async fn ensure_both() -> Result<(), String> {
    ensure("gh").await?;
    ensure("glab").await
}

/// Agents find it too: linked in `~/.local/bin`, which their PATH has
/// first, except on a Mac that has one of its own.
fn installer(program: &str) -> String {
    let arches: String = RELEASES
        .iter()
        .map(|(machine, gh, gh_sum, glab, glab_sum)| {
            let (asset, sum) = if program == "gh" {
                (gh, gh_sum)
            } else {
                (glab, glab_sum)
            };
            format!("  {machine}) asset={asset}; sum={sum} ;;\n")
        })
        .collect();
    let base = if program == "gh" {
        format!("https://github.com/cli/cli/releases/download/v{GH}/gh_{GH}_")
    } else {
        format!("https://gitlab.com/gitlab-org/cli/-/releases/v{GLAB}/downloads/glab_{GLAB}_")
    };
    format!(
        r#"set -euo pipefail
dir="$HOME/.dcc/tools/forge"
mkdir -p "$dir/bin" "$HOME/.local/bin"
cd "$dir"
case "$(uname -s)-$(uname -m)" in
{arches}  *) echo "Computador sem suporte: $(uname -s) $(uname -m)"; exit 1 ;;
esac
{FETCH}
fetch "{base}$asset" "$sum" "{program}-$asset"
rm -rf "new-{program}"
mkdir "new-{program}"
case "$asset" in
  *.zip) unzip -q "{program}-$asset" -d "new-{program}" ;;
  *) tar -xzf "{program}-$asset" -C "new-{program}" ;;
esac || {{ rm -rf "new-{program}"; echo "Faltou espaço em disco"; exit 1; }}
found="$(find "new-{program}" -type f -path '*bin/{program}' | head -n 1)"
[ -n "$found" ] || {{ echo "O arquivo baixado não tem o {program}"; exit 1; }}
chmod 755 "$found"
"$found" --version >/dev/null 2>&1 || {{ echo "O {program} não funcionou nesta máquina"; exit 1; }}
mv -f "$found" "bin/{program}"
rm -rf "new-{program}" "{program}-$asset"
if [ "$(uname -s)" = Linux ] || ! command -v {program} >/dev/null 2>&1; then
  ln -sf "$dir/bin/{program}" "$HOME/.local/bin/{program}"
fi
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_program_comes_from_its_maker_with_its_own_sum() {
        for (program, from) in [
            ("gh", "github.com/cli/cli"),
            ("glab", "gitlab.com/gitlab-org/cli"),
        ] {
            let script = installer(program);
            assert!(script.contains(from) && !script.contains("sudo"));
            for (machine, gh, gh_sum, glab, glab_sum) in RELEASES {
                let (asset, sum) = if program == "gh" {
                    (gh, gh_sum)
                } else {
                    (glab, glab_sum)
                };
                assert!(script.contains(&format!("{machine}) asset={asset}; sum={sum} ;;")));
            }
        }
    }

    #[test]
    fn what_is_running_is_said_before_what_is_there() {
        assert_eq!(
            shown(Some(&ProgramsStep::Installing)),
            ProgramsStep::Installing
        );
        assert_eq!(shown(Some(&ProgramsStep::Waiting)), ProgramsStep::Waiting);
    }
}
