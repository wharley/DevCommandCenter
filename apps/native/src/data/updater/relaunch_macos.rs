//! Opening the new app once this one is gone. macOS may still list the old
//! process for a moment after it ends, and then refuses to open the app
//! (`-600 procNotFound`). GPUI's own restart asks once, so an update could
//! end with nothing open. This asks again until the app runs.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};

/// `$0` the process to wait for, `$1` what opens an app, `$2` the app, `$3`
/// its executable: opened at most 15 times, each given 2 s to show up.
const SCRIPT: &str = r#"
while kill -0 "$0" 2>/dev/null; do sleep 0.1; done
for attempt in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
  "$1" "$2"
  for look in 1 2 3 4 5 6 7 8 9 10; do
    if ps -axo comm= | grep -Fxq -- "$3"; then exit 0; fi
    sleep 0.2
  done
done
exit 1
"#;

/// Leaves a helper that opens the running app's bundle after this process
/// ends; the caller quits.
pub fn relaunch() -> Result<(), String> {
    let app = super::install_macos::running_bundle()?;
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let name = executable.file_name().ok_or("the app has no executable")?;
    // The swap moved the running file aside: the new one has its old place.
    let executable = app.join("Contents").join("MacOS").join(name);
    helper(
        std::process::id(),
        Path::new("/usr/bin/open"),
        &app,
        &executable,
    )
    .map(drop)
    .map_err(|error| error.to_string())
}

fn helper(pid: u32, open: &Path, app: &Path, executable: &Path) -> std::io::Result<Child> {
    Command::new("/bin/bash")
        .arg("-c")
        .arg(SCRIPT)
        .arg(pid.to_string())
        .args([open, app, executable])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Its own group: it outlives this app.
        .process_group(0)
        .spawn()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// An "open" that notes each call and, from the `works_at`th on, starts
    /// something under the app's name for a few seconds.
    fn opener(folder: &Path, works_at: u32) -> std::path::PathBuf {
        let path = folder.join("open");
        let script = format!(
            "#!/bin/bash\necho x >> \"$1/calls\"\n\
             if [ \"$(wc -l < \"$1/calls\")\" -lt {works_at} ]; then exit 1; fi\n\
             (exec -a \"$1/run me\" /bin/sleep 3) >/dev/null 2>&1 &\n"
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn calls(folder: &Path) -> usize {
        std::fs::read_to_string(folder.join("calls"))
            .unwrap_or_default()
            .lines()
            .count()
    }

    #[test]
    fn a_refused_open_is_asked_again_and_a_running_app_is_not() {
        for works_at in [1, 2] {
            let dir = tempfile::tempdir().unwrap();
            let executable = dir.path().join("run me");
            let open = opener(dir.path(), works_at);
            let mut old = Command::new("/bin/sleep").arg("0.5").spawn().unwrap();
            let mut helper = helper(old.id(), &open, dir.path(), &executable).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(200));
            assert_eq!(calls(dir.path()), 0, "the old app is still open");
            old.wait().unwrap();
            assert!(helper.wait().unwrap().success());
            assert_eq!(calls(dir.path()), works_at as usize);
        }
    }
}
