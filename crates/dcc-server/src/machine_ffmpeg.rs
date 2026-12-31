//! The converter of a machine: a static ffmpeg from a fixed release, checked
//! by its sha256, in `~/.dcc/tools/audio`. "Entender áudio anexado" and the
//! video of a test use the same one; whichever comes first downloads it, and
//! the other finds it there. Nobody installs it by hand.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use dcc_infra::machine_audio::tools_dir;

use crate::machine_download::FETCH;

/// Static ffmpeg 6.1.1: (`uname -m`, asset, sha256, bytes).
const URL: &str = "https://github.com/eugeneware/ffmpeg-static/releases/download/b6.1.1";
pub const FFMPEG: [(&str, &str, &str, u64); 2] = [
    (
        "x86_64",
        "ffmpeg-linux-x64.gz",
        "bfe8a8fc511530457b528c48d77b5737527b504a3797a9bc4866aeca69c2dffa",
        29_354_986,
    ),
    (
        "aarch64",
        "ffmpeg-linux-arm64.gz",
        "754a678672298bc68156adff58aa7385a592c2b30b1d0ae8750c45c915c4bac0",
        25_568_691,
    ),
];

/// In the tools' folder, held by one installer at a time: it says which
/// asset is this processor's and leaves `ffmpeg` ready to run. A download
/// that stopped goes on from where it was.
pub fn steps() -> String {
    let arches: String = FFMPEG
        .iter()
        .map(|(arch, asset, sum, _)| format!("  {arch}) asset={asset}; sum={sum} ;;\n"))
        .collect();
    format!(
        r#"case "$(uname -m)" in
{arches}  *) echo "Processador sem suporte: $(uname -m)"; exit 1 ;;
esac
{FETCH}if ! ./ffmpeg -version >/dev/null 2>&1; then
  fetch "{URL}/$asset" "$sum" ffmpeg.gz
  gzip -dc ffmpeg.gz > ffmpeg.new || {{ rm -f ffmpeg.new; echo "Faltou espaço em disco"; exit 1; }}
  chmod 755 ffmpeg.new
  mv -f ffmpeg.new ffmpeg
  rm -f ffmpeg.gz
fi
"#
    )
}

fn alone() -> String {
    format!(
        r#"set -euo pipefail
mkdir -p "$HOME/.dcc/tools/audio"
cd "$HOME/.dcc/tools/audio"
exec 9>lock
flock 9
{}"#,
        steps()
    )
}

/// The converter, being downloaded when this machine has none yet.
pub struct Converter {
    path: PathBuf,
    installing: Option<Child>,
}

impl Converter {
    pub fn of(home: &Path) -> Self {
        let path = tools_dir(home).join("ffmpeg");
        let installing = (!path.is_file() && cfg!(target_os = "linux"))
            .then(|| {
                Command::new("bash")
                    .args(["-c", &alone()])
                    .env("HOME", home)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .ok()
            })
            .flatten();
        Self { path, installing }
    }

    /// Where it is, waiting for a download that is still going on.
    pub fn ready(mut self, wait: Duration) -> Result<PathBuf, String> {
        let until = Instant::now() + wait;
        while !self.path.is_file() {
            let going = self
                .installing
                .as_mut()
                .is_some_and(|child| matches!(child.try_wait(), Ok(None)));
            if !going && !self.path.is_file() {
                return Err("this machine has no video converter".into());
            }
            if Instant::now() > until {
                return Err("this machine's video converter is still being downloaded".into());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        Ok(self.path.clone())
    }
}

/// The download goes on for the next test; it only is not left a zombie.
impl Drop for Converter {
    fn drop(&mut self) {
        if let Some(mut child) = self.installing.take() {
            std::thread::spawn(move || child.wait());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_converter_alone_is_checked_and_never_downloaded_twice_at_once() {
        let script = alone();
        assert!(script.contains("sha256sum -c") && script.contains("flock 9"));
        assert!(!script.contains("sudo") && !script.contains("model"));
        let parsed = Command::new("bash").args(["-n", "-c", &script]).output().unwrap();
        assert!(parsed.status.success(), "{}", String::from_utf8_lossy(&parsed.stderr));
    }
}
