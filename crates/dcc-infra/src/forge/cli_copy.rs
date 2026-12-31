//! DCC's own copy of `gh` and `glab`, in `~/.dcc/tools/forge/bin`, for a
//! computer that has none or has one too old to sign in from here. Whoever
//! uses DCC installs nothing by hand.

use std::path::PathBuf;

use crate::forge::{resolve_cli_binary, run_forge_cli_command};

/// `glab auth login --device` came with this one.
const GLAB_WITH_CODES: (u32, u32, u32) = (1, 98, 1);
/// `gh pr comment --attach` came with this one.
const GH_WITH_FILES: (u32, u32, u32) = (2, 99, 0);

pub fn dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
    Some(PathBuf::from(home).join(".dcc/tools/forge/bin"))
}

pub fn installed(program: &str) -> Option<PathBuf> {
    dir()
        .map(|dir| dir.join(program))
        .filter(|path| path.is_file())
}

/// Whether this computer's `gh` or `glab` does all DCC asks of it.
pub fn serves(program: &str) -> bool {
    let Ok(cli) = resolve_cli_binary(program) else {
        return false;
    };
    program != "glab" || is_at_least(&cli, GLAB_WITH_CODES)
}

/// Whether this computer's `gh` sends files with a comment.
pub fn sends_files() -> bool {
    resolve_cli_binary("gh").is_ok_and(|cli| is_at_least(&cli, GH_WITH_FILES))
}

fn is_at_least(cli: &std::path::Path, wanted: (u32, u32, u32)) -> bool {
    run_forge_cli_command(cli, |command| {
        command.arg("--version");
    })
    .ok()
    .and_then(|output| version(&String::from_utf8_lossy(&output.stdout)))
    .is_some_and(|version| version >= wanted)
}

/// "glab 1.95.0 (…)", "glab version 1.36.0 (…)".
fn version(said: &str) -> Option<(u32, u32, u32)> {
    said.split_whitespace().find_map(|word| {
        let mut parts = word.trim_start_matches('v').split('.');
        let mut next = || parts.next()?.parse().ok();
        Some((next()?, next()?, next()?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_glab_is_told_from_one_that_signs_in_by_code() {
        assert!(version("glab 1.95.0 (e54003e6)").unwrap() < GLAB_WITH_CODES);
        assert!(version("glab version 1.53.0 (2025-02-20)").unwrap() < GLAB_WITH_CODES);
        assert!(version("glab 1.141.0 (ab12)").unwrap() > GLAB_WITH_CODES);
        assert_eq!(version("glab DEV"), None);
        assert!(version("gh version 2.92.0 (2026-04-28)").unwrap() < GH_WITH_FILES);
        assert!(version("gh version 2.108.0 (2026-12-10)").unwrap() > GH_WITH_FILES);
    }
}
