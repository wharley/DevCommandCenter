//! "Ativar TypeScript/Python": the server goes into `~/.dcc/lsp` with the
//! person's own npm (`npm --prefix`), never globally and never by itself.
//! Rust and Go servers come from their toolchains; DCC only finds them.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::servers::{dcc_lsp_dir, home, Language};

/// The npm package DCC installs for a language.
pub fn npm_package(language: Language) -> Option<&'static str> {
    match language {
        Language::TypeScript => Some("@vtsls/language-server"),
        Language::Python => Some("pyright"),
        Language::Rust | Language::Go => None,
    }
}

/// The places Node lives besides PATH: nvm's versions, newest first, the
/// `~/.local/bin` a machine's "Preparar a máquina" links it into, and
/// Homebrew.
fn node_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = home() {
        if let Ok(entries) = std::fs::read_dir(home.join(".nvm/versions/node")) {
            let mut found: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|entry| entry.path().join("bin"))
                .filter(|dir| dir.is_dir())
                .collect();
            found.sort_by(|a, b| b.cmp(a));
            dirs.extend(found);
        }
        dirs.push(home.join(".local/bin"));
    }
    dirs.push(PathBuf::from("/opt/homebrew/bin"));
    dirs.push(PathBuf::from("/usr/local/bin"));
    dirs
}

/// PATH with Node's places after it, so a server written in Node (its
/// `#!/usr/bin/env node`) starts even if the app's PATH lacks it.
pub fn child_path() -> std::ffi::OsString {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    for dir in node_dirs() {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

fn find_npm() -> Option<PathBuf> {
    std::env::split_paths(&child_path())
        .map(|dir| dir.join("npm"))
        .find(|npm| npm.is_file())
}

/// The version DCC installed, if it did.
pub fn installed_version(language: Language) -> Option<String> {
    let package = npm_package(language)?;
    let manifest = dcc_lsp_dir()?
        .join("node_modules")
        .join(package)
        .join("package.json");
    version_of(&manifest)
}

fn version_of(manifest: &Path) -> Option<String> {
    let text = std::fs::read_to_string(manifest).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    value.get("version")?.as_str().map(str::to_string)
}

/// Installs (or updates to the latest) the language's server. Blocks for
/// as long as npm takes.
pub fn install(language: Language) -> Result<String, String> {
    let package = npm_package(language).ok_or("no npm package for this language")?;
    let npm = find_npm().ok_or_else(|| "npm not found".to_string())?;
    let dir = dcc_lsp_dir().ok_or("no home directory")?;
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let output = Command::new(&npm)
        .arg("--prefix")
        .arg(&dir)
        .args(["install", "--no-fund", "--no-audit", "--save"])
        .arg(format!("{package}@latest"))
        .current_dir(&dir)
        .env("PATH", child_path())
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("{}: {error}", npm.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: Vec<&str> = stderr.lines().rev().take(8).collect();
        return Err(tail.into_iter().rev().collect::<Vec<_>>().join("\n"));
    }
    installed_version(language).ok_or_else(|| "installed, but no version found".to_string())
}

/// Resident memory of a process and everything it started, in bytes
/// (`ps`): a server's real work runs in its children (vtsls → tsserver).
pub fn memory_of(pid: u32) -> Option<u64> {
    let output = Command::new("ps")
        .args(["-A", "-o", "pid=,ppid=,rss="])
        .output()
        .ok()?;
    let table: Vec<(u32, u32, u64)> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace().map(str::parse::<u64>);
            Some((
                parts.next()?.ok()? as u32,
                parts.next()?.ok()? as u32,
                parts.next()?.ok()?,
            ))
        })
        .collect();
    tree_memory(pid, &table)
}

/// The kilobytes of `pid` and its descendants, as bytes.
fn tree_memory(pid: u32, table: &[(u32, u32, u64)]) -> Option<u64> {
    table.iter().find(|row| row.0 == pid)?;
    let mut total = 0;
    let mut pending = vec![pid];
    while let Some(next) = pending.pop() {
        for (child, parent, rss) in table {
            if *child == next {
                total += rss;
            }
            if *parent == next && *child != next {
                pending.push(*child);
            }
        }
    }
    Some(total * 1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_node_servers_are_installed_by_dcc() {
        assert_eq!(
            npm_package(Language::TypeScript),
            Some("@vtsls/language-server")
        );
        assert_eq!(npm_package(Language::Python), Some("pyright"));
        assert!(npm_package(Language::Rust).is_none());
        assert!(install(Language::Go).is_err());
    }

    #[test]
    fn a_manifest_gives_its_version() {
        let dir = std::env::temp_dir().join(format!("dcc-lsp-version-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = dir.join("package.json");
        std::fs::write(&manifest, r#"{"name":"x","version":"0.2.9"}"#).unwrap();
        assert_eq!(version_of(&manifest).as_deref(), Some("0.2.9"));
        assert!(version_of(&dir.join("missing.json")).is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_servers_memory_counts_its_children() {
        let table = [(10, 1, 100), (11, 10, 300), (12, 11, 50), (20, 1, 999)];
        assert_eq!(tree_memory(10, &table), Some(450 * 1024));
        assert_eq!(tree_memory(99, &table), None);
    }

    #[test]
    fn this_process_has_memory() {
        assert!(memory_of(std::process::id()).is_some_and(|bytes| bytes > 0));
    }
}
