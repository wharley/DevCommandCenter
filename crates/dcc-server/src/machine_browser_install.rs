//! The machine's own browser, installed by "Preparar a máquina": Chrome for
//! Testing's headless shell of a fixed version, checked by its size and
//! SHA-256 (T3's `PreviewBrowser.ts` pins the same release), into
//! `~/.dcc/browser/<version>/`, without sudo. A download that stopped goes on
//! from where it was (`machine_download::FETCH`); DCC unpacks it itself, so
//! the machine needs no `unzip`; and nothing counts as installed until it
//! opened a page inside its sandbox (`server_install::browser_sandbox`).

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::machine_download::FETCH;
use crate::machine_prepare::run_installer;

/// Never below 156.0.8078.70: older shells trust revoked intermediates (T3).
pub const VERSION: &str = "159.0.8154.112";
/// (`uname -m`, Chrome's name for it, bytes, SHA-256) of each zip at
/// googlechromelabs.github.io/chrome-for-testing.
const ARCHIVES: [(&str, &str, u64, &str); 2] = [
    (
        "x86_64",
        "linux64",
        131_970_436,
        "698e182d4e1144476a76e1453057a7cd8b4a5532270ff8813942df620b02a802",
    ),
    (
        "aarch64",
        "linux-arm64",
        130_065_932,
        "c9133d3f2ab193c266b6b5611e65d30813c8168896e15d00440df4030757bd00",
    ),
];
const ZIP: &str = "browser.zip";
/// A page that only a working browser writes back.
const PROBE: &str = "data:text/html,<p>dcc-browser-ok</p>";

fn archive() -> Option<(&'static str, u64, &'static str)> {
    ARCHIVES
        .iter()
        .find(|(arch, ..)| *arch == std::env::consts::ARCH)
        .map(|(_, platform, bytes, sum)| (*platform, *bytes, *sum))
}

/// `~/.dcc/browser/<version>`.
pub fn dir(home: &Path) -> PathBuf {
    home.join(".dcc/browser").join(VERSION)
}

/// The browser itself, where `browser_sandbox`'s profile expects it.
pub fn executable(home: &Path) -> Option<PathBuf> {
    let (platform, ..) = archive()?;
    Some(
        dir(home)
            .join(format!("chrome-headless-shell-{platform}"))
            .join("chrome-headless-shell"),
    )
}

/// Downloaded, unpacked and tried out.
pub fn ready(home: &Path) -> bool {
    dir(home).join("ready").exists() && executable(home).is_some_and(|path| path.exists())
}

/// How much of the download is on disk; 100 once it is unpacked.
pub fn percent(home: &Path) -> u8 {
    let Some((_, bytes, _)) = archive() else {
        return 0;
    };
    if executable(home).is_some_and(|path| path.exists()) {
        return 100;
    }
    let dir = dir(home);
    let size = |name: &str| std::fs::metadata(dir.join(name)).map_or(0, |file| file.len());
    let got = size(ZIP).max(size(&format!("{ZIP}.part"))).min(bytes);
    (got * 100 / bytes) as u8
}

/// The download, as the machine runs it: one at a time, resumed, checked.
fn download_script() -> Option<String> {
    let (platform, _, sum) = archive()?;
    let url = format!(
        "https://storage.googleapis.com/chrome-for-testing-public/{VERSION}/{platform}/chrome-headless-shell-{platform}.zip"
    );
    Some(format!(
        r#"set -euo pipefail
dir="$HOME/.dcc/browser/{VERSION}"
mkdir -p "$dir"
cd "$dir"
exec 9>lock
flock 9
{FETCH}fetch "{url}" "{sum}" {ZIP}
"#
    ))
}

/// Everything under `chrome-headless-shell-<platform>/`, with its modes;
/// any entry that would land outside the folder stops it.
fn unpack(zip_path: &Path, into: &Path) -> Result<(), String> {
    let file = std::fs::File::open(zip_path).map_err(|error| error.to_string())?;
    let mut zip =
        zip::ZipArchive::new(file).map_err(|_| "O arquivo baixado veio errado".to_string())?;
    let staging = into.with_extension("part");
    let _ = std::fs::remove_dir_all(&staging);
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(|error| error.to_string())?;
        let Some(name) = entry.enclosed_name() else {
            return Err("O arquivo baixado tem um caminho inseguro".into());
        };
        let path = staging.join(name);
        if entry.is_dir() {
            std::fs::create_dir_all(&path).map_err(|error| error.to_string())?;
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let mut out =
            std::fs::File::create(&path).map_err(|_| "Faltou espaço em disco".to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|_| "Faltou espaço em disco".to_string())?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode & 0o755));
        }
    }
    for child in std::fs::read_dir(&staging).map_err(|error| error.to_string())? {
        let child = child.map_err(|error| error.to_string())?;
        let target = into.join(child.file_name());
        let _ = std::fs::remove_dir_all(&target);
        std::fs::rename(child.path(), target).map_err(|error| error.to_string())?;
    }
    let _ = std::fs::remove_dir_all(&staging);
    Ok(())
}

/// What a browser that did not open printed, as the person reads it.
pub(crate) fn why_not(output: &str, root: bool) -> String {
    if root {
        return "O DCC desta máquina roda como root, e o navegador não abre protegido assim".into();
    }
    if output.contains("No usable sandbox") {
        return "A proteção do navegador não está liberada nesta máquina".into();
    }
    if let Some(library) = output
        .split("error while loading shared libraries: ")
        .nth(1)
        .and_then(|rest| rest.split(':').next())
    {
        return format!("Falta a biblioteca {library} nesta máquina");
    }
    "O navegador não abriu nesta máquina".into()
}

/// Opens one page inside the sandbox and reads it back.
async fn try_out(executable: &Path) -> Result<(), String> {
    let profile = executable
        .parent()
        .and_then(Path::parent)
        .map(|dir| dir.join("probe-profile"))
        .ok_or("O navegador não está numa pasta própria")?;
    let _ = std::fs::remove_dir_all(&profile);
    let run = tokio::process::Command::new(executable)
        .arg(format!("--user-data-dir={}", profile.display()))
        .args(["--no-first-run", "--dump-dom", PROBE])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(Duration::from_secs(60), run)
        .await
        .map_err(|_| "O navegador não respondeu em 60 s".to_string())?
        .map_err(|error| error.to_string())?;
    let _ = std::fs::remove_dir_all(&profile);
    let text = String::from_utf8_lossy(&output.stdout);
    if text.contains("dcc-browser-ok") {
        return Ok(());
    }
    let root = unsafe { libc::geteuid() } == 0;
    Err(why_not(&String::from_utf8_lossy(&output.stderr), root))
}

/// Downloads, unpacks and tries it out; again on a machine that has it ends
/// at once.
pub async fn install() -> Result<(), String> {
    let home = std::env::var("HOME")
        .map(PathBuf::from)
        .map_err(|_| "HOME não está definido".to_string())?;
    if ready(&home) {
        return Ok(());
    }
    let script = download_script()
        .ok_or_else(|| format!("Processador sem navegador: {}", std::env::consts::ARCH))?;
    let executable = executable(&home).ok_or("Processador sem navegador")?;
    if !executable.exists() {
        run_installer(&script).await?;
        let dir = dir(&home);
        let zip = dir.join(ZIP);
        let into = dir.clone();
        tokio::task::spawn_blocking(move || unpack(&zip, &into))
            .await
            .map_err(|error| error.to_string())??;
        let _ = std::fs::remove_file(dir.join(ZIP));
    }
    try_out(&executable).await?;
    std::fs::write(dir(&home).join("ready"), VERSION).map_err(|error| error.to_string())?;
    crate::machine_browser_fonts::install(&home).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn the_download_is_pinned_checked_and_resumed() {
        let script = download_script().unwrap_or_default();
        if archive().is_none() {
            return;
        }
        assert!(script.contains(&format!("chrome-for-testing-public/{VERSION}/")));
        assert!(script.contains("sha256sum -c") && script.contains("-C - -o"));
        assert!(script.contains("flock 9"));
        assert!(!script.contains("sudo"));
        let parsed = std::process::Command::new("bash")
            .args(["-n", "-c", &script])
            .output()
            .unwrap();
        assert!(parsed.status.success());
    }

    /// A segment of `browser_sandbox`'s glob against a real path's.
    fn matches(glob: &str, path: &str) -> bool {
        let (globs, parts): (Vec<_>, Vec<_>) =
            (glob.split('/').collect(), path.split('/').collect());
        globs.len() == parts.len()
            && globs
                .iter()
                .zip(&parts)
                .all(|(glob, part)| match glob.split_once('*') {
                    Some((head, tail)) => part.starts_with(head) && part.ends_with(tail),
                    None => glob == part,
                })
    }

    #[test]
    fn the_browser_lands_where_the_sandbox_profile_allows_it() {
        let glob = crate::server_install::browser_sandbox::binary_glob("/home/dcc");
        for (_, platform, ..) in ARCHIVES {
            let path = format!(
                "/home/dcc/.dcc/browser/{VERSION}/chrome-headless-shell-{platform}/chrome-headless-shell"
            );
            assert!(matches(&glob, &path), "{path} vs {glob}");
        }
        if let Some(path) = executable(Path::new("/home/dcc")) {
            assert!(matches(&glob, &path.display().to_string()));
        }
    }

    #[test]
    fn it_is_ready_only_once_tried_and_counts_its_download() {
        let home = tempfile::tempdir().unwrap();
        let Some((_, bytes, _)) = archive() else {
            return;
        };
        let dir = dir(home.path());
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(percent(home.path()), 0);
        let part = std::fs::File::create(dir.join(format!("{ZIP}.part"))).unwrap();
        part.set_len(bytes / 2).unwrap();
        assert!((49..=50).contains(&percent(home.path())));
        let exe = executable(home.path()).unwrap();
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, "").unwrap();
        assert_eq!(percent(home.path()), 100);
        assert!(!ready(home.path()), "unpacked is not yet tried");
        std::fs::write(dir.join("ready"), VERSION).unwrap();
        assert!(ready(home.path()));
    }

    #[test]
    fn it_unpacks_with_modes_and_refuses_a_way_out() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("a.zip");
        {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
            let exec = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
            zip.start_file("chrome-headless-shell-linux64/chrome-headless-shell", exec)
                .unwrap();
            zip.write_all(b"#!/bin/sh\n").unwrap();
            zip.finish().unwrap();
        }
        let into = tmp.path().join("v");
        std::fs::create_dir_all(&into).unwrap();
        unpack(&zip_path, &into).unwrap();
        let exe = into.join("chrome-headless-shell-linux64/chrome-headless-shell");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&exe).unwrap().permissions().mode() & 0o111,
                0o111
            );
        }
        let bad = tmp.path().join("bad.zip");
        {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&bad).unwrap());
            zip.start_file("../fora", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.finish().unwrap();
        }
        assert!(unpack(&bad, &into).is_err());
        assert!(!tmp.path().join("fora").exists());
    }

    #[test]
    fn a_browser_that_did_not_open_says_why() {
        assert_eq!(
            why_not(
                "FATAL: No usable sandbox! If you are running on Ubuntu",
                false
            ),
            "A proteção do navegador não está liberada nesta máquina"
        );
        assert_eq!(
            why_not(
                "chrome-headless-shell: error while loading shared libraries: libnss3.so: cannot open",
                false
            ),
            "Falta a biblioteca libnss3.so nesta máquina"
        );
        assert!(why_not("", true).contains("root"));
    }
}
