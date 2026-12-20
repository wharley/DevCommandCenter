//! "Entender áudio anexado" in "Preparar a máquina" (`docs/mockups/
//! audio-na-maquina.html`, local): the converter and the model the engine's
//! transcriber needs (`dcc_infra::machine_audio`), downloaded by this
//! machine into `~/.dcc/tools/audio`, without sudo, each from a fixed
//! release checked by its sha256. A download that stopped goes on from where
//! it was, and nothing counts as installed until a real transcription ran.

use std::path::{Path, PathBuf};

use dcc_infra::machine_audio::{ready, tools_dir, transcriber};
use serde::Serialize;

/// Whisper large-v3-turbo (q5_0): the smaller ones get too many words wrong.
const MODEL_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo-q5_0.bin";
const MODEL_SHA256: &str = "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2";
const MODEL_BYTES: u64 = 574_041_195;

/// Static ffmpeg 6.1.1: (`uname -m`, asset, sha256, bytes).
const FFMPEG_URL: &str = "https://github.com/eugeneware/ffmpeg-static/releases/download/b6.1.1";
const FFMPEG: [(&str, &str, &str, u64); 2] = [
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum AudioStep {
    /// Not asked for yet: "Falta instalar".
    Missing,
    Waiting,
    Installing {
        /// Of the download; 100 while it is tried out.
        percent: u8,
    },
    Installed,
    Failed {
        message: String,
    },
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// What the desktop shows: the disk says what is installed (it outlives this
/// process), the queue says the rest. `None` where the engine has no
/// transcriber, and the desktop then shows no row.
pub fn shown(step: Option<&AudioStep>) -> Option<AudioStep> {
    let home = home()?;
    transcriber(&home)?;
    Some(shown_in(&home, step))
}

fn shown_in(home: &Path, step: Option<&AudioStep>) -> AudioStep {
    match step {
        Some(AudioStep::Installing { .. }) => AudioStep::Installing {
            percent: percent(&tools_dir(home)),
        },
        Some(AudioStep::Waiting) => AudioStep::Waiting,
        _ if ready(home) => AudioStep::Installed,
        Some(AudioStep::Failed { message }) => AudioStep::Failed {
            message: message.clone(),
        },
        _ => AudioStep::Missing,
    }
}

/// How much of both downloads is on disk.
fn percent(dir: &Path) -> u8 {
    let size = |name: &str| std::fs::metadata(dir.join(name)).map_or(0, |file| file.len());
    let ffmpeg = FFMPEG
        .iter()
        .find(|(arch, ..)| *arch == std::env::consts::ARCH)
        .map_or(FFMPEG[0].3, |(.., bytes)| *bytes);
    let got = if dir.join("ffmpeg").exists() {
        ffmpeg
    } else {
        size("ffmpeg.gz.part").min(ffmpeg)
    } + size("model.bin")
        .max(size("model.bin.part"))
        .min(MODEL_BYTES);
    (got * 100 / (ffmpeg + MODEL_BYTES)) as u8
}

/// Downloads, checks and tries it out. What it prints when it fails is what
/// the person reads.
pub fn installer() -> String {
    let arches: String = FFMPEG
        .iter()
        .map(|(arch, asset, sum, _)| format!("  {arch}) asset={asset}; sum={sum} ;;\n"))
        .collect();
    format!(
        r#"set -euo pipefail
dir="$HOME/.dcc/tools/audio"
engine="$HOME/.dcc/runtime/current/whisper"
mkdir -p "$dir"
cd "$dir"
# A download survives a restart of DCC here: another one waits for it, then
# finds it done.
exec 9>lock
flock 9
rm -f ready
case "$(uname -m)" in
{arches}  *) echo "Processador sem suporte: $(uname -m)"; exit 1 ;;
esac
same() {{ [ -f "$1" ] && echo "$2  $1" | sha256sum -c - >/dev/null 2>&1; }}
fetch() {{ # url, sha256, file
  if same "$3" "$2"; then return; fi
  if ! same "$3.part" "$2"; then
    code=0
    curl -fsSL --retry 3 --speed-time 60 --speed-limit 1024 -C - -o "$3.part" "$1" 2>/dev/null || code=$?
    case "$code" in
      0) ;;
      23) echo "Faltou espaço em disco"; exit 1 ;;
      *) echo "O download parou no meio"; exit 1 ;;
    esac
    same "$3.part" "$2" || {{ rm -f "$3.part"; echo "O arquivo baixado veio errado"; exit 1; }}
  fi
  mv -f "$3.part" "$3"
}}
if ! ./ffmpeg -version >/dev/null 2>&1; then
  fetch "{FFMPEG_URL}/$asset" "$sum" ffmpeg.gz
  gzip -dc ffmpeg.gz > ffmpeg.new || {{ rm -f ffmpeg.new; echo "Faltou espaço em disco"; exit 1; }}
  chmod 755 ffmpeg.new
  mv -f ffmpeg.new ffmpeg
  rm -f ffmpeg.gz
fi
fetch "{MODEL_URL}" "{MODEL_SHA256}" model.bin
# One second of silence through all of it: this processor runs it.
try=$(mktemp -d)
trap 'rm -rf "$try"' EXIT
./ffmpeg -nostdin -v error -f lavfi -i anullsrc=r=16000:cl=mono -t 1 "$try/try.ogg" 2>/dev/null \
  && "$engine/transcribe" -l pt "$try/try.ogg" >/dev/null 2>"$try/log" \
  || {{ echo "Não funcionou nesta máquina. $(tail -n 1 "$try/log" 2>/dev/null)"; exit 1; }}
touch ready
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine() -> tempfile::TempDir {
        let home = tempfile::tempdir().unwrap();
        let engine = home.path().join(".dcc/runtime/current/whisper");
        std::fs::create_dir_all(&engine).unwrap();
        std::fs::write(engine.join("transcribe"), "").unwrap();
        std::fs::create_dir_all(tools_dir(home.path())).unwrap();
        home
    }

    #[test]
    fn the_disk_says_it_is_installed_after_a_restart() {
        let home = machine();
        let home = home.path();
        assert_eq!(shown_in(home, None), AudioStep::Missing);
        let failed = AudioStep::Failed {
            message: "O download parou no meio".into(),
        };
        assert_eq!(shown_in(home, Some(&failed)), failed);
        std::fs::write(tools_dir(home).join("ready"), "").unwrap();
        assert_eq!(shown_in(home, None), AudioStep::Installed);
    }

    #[test]
    fn the_percent_is_what_is_on_disk() {
        let home = machine();
        let dir = tools_dir(home.path());
        let installing = Some(AudioStep::Installing { percent: 0 });
        assert_eq!(
            shown_in(home.path(), installing.as_ref()),
            AudioStep::Installing { percent: 0 }
        );
        std::fs::write(dir.join("ffmpeg"), "").unwrap();
        let part = std::fs::File::create(dir.join("model.bin.part")).unwrap();
        part.set_len(MODEL_BYTES / 2).unwrap();
        let half = percent(&dir);
        assert!((50..=54).contains(&half), "{half}");
        part.set_len(MODEL_BYTES).unwrap();
        assert_eq!(percent(&dir), 100);
    }

    #[test]
    fn the_installer_checks_resumes_and_tries_it_out() {
        let script = installer();
        assert!(script.contains(MODEL_SHA256) && script.contains("sha256sum -c"));
        assert!(script.contains("-C - -o"), "goes on from where it stopped");
        assert!(!script.contains("sudo"));
        assert!(script.contains("flock 9"), "never two on the same file");
        let tried = script.find("transcribe\" -l pt").unwrap();
        assert!(tried < script.find("touch ready").unwrap());
        for script in [
            script.as_str(),
            include_str!("../../../scripts/machine-audio/transcribe"),
        ] {
            let parsed = std::process::Command::new("bash")
                .args(["-n", "-c", script])
                .output()
                .unwrap();
            assert!(
                parsed.status.success(),
                "{}",
                String::from_utf8_lossy(&parsed.stderr)
            );
        }
    }
}
