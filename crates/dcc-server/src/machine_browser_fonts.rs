//! Emoji and symbols on the machine's own browser. A Linux server comes with
//! letters only, so a page's 🛒, ✓ or ☰ are empty boxes there: in the panel,
//! and in the screenshots an agent judges the page by. Fonts of a fixed
//! version, checked by their SHA-256, go to the user's own fonts, without
//! sudo, with the browser (`machine_browser_install`) or, on a machine that
//! had the browser before this, when DCC starts there.
//!
//! The letters are there, but such a server answers the fixed-width ones to
//! whoever asks for the system's (`system-ui`, Tailwind's default): the page
//! looked typed. A rule of the user's own says which is which.
//!
//! The browser works without them: a download that failed is tried again at
//! the next start and stops nothing.

use std::path::Path;

use crate::machine_browser_install::ready;
use crate::machine_download::FETCH;
use crate::machine_prepare::run_installer;

struct Font {
    /// Fontconfig's question: does a font of the machine already draw this?
    has: &'static str,
    url: &'static str,
    sum: &'static str,
    file: &'static str,
}

const FONTS: &[Font] = &[
    // googlefonts/noto-emoji, release v2026-09-24-unicode18_0. 🛒
    Font {
        has: ":charset=1f6d2:color=true",
        url: "https://raw.githubusercontent.com/googlefonts/noto-emoji/e20cbc2bbec1926686be9f9bee7d1d2cfa1fea0e/2D/fonts/NotoColorEmoji.ttf",
        sum: "15671215ab769fdc7162a045d56fd7d7e477c51b04e6b3c761d914d8fdd6cc44",
        file: "NotoColorEmoji.ttf",
    },
    // notofonts/notofonts.github.io. ✓ ★ ☰
    Font {
        has: ":charset=2605 2630 2713",
        url: "https://raw.githubusercontent.com/notofonts/notofonts.github.io/fbe71b8489db71939ab646f91dd3fb6e8d9cdc82/fonts/NotoSansSymbols2/hinted/ttf/NotoSansSymbols2-Regular.ttf",
        sum: "c4a0a80f0041ce4be81e2478faad22776d23edb98ae3f0d19bd37044820ecf9d",
        file: "NotoSansSymbols2-Regular.ttf",
    },
    // The same. ⋮ ⋯ ⟳ ↻
    Font {
        has: ":charset=21bb 22ee 22ef 27f3",
        url: "https://raw.githubusercontent.com/notofonts/notofonts.github.io/fbe71b8489db71939ab646f91dd3fb6e8d9cdc82/fonts/NotoSansMath/hinted/ttf/NotoSansMath-Regular.ttf",
        sum: "d51afd5739c7ba6c44fcab35a88160e25dfb69a2d4ad0bd99533f8d894af1f96",
        file: "NotoSansMath-Regular.ttf",
    },
];

/// One at a time, resumed and checked; nothing to do where the machine
/// already has it.
fn script(font: &Font) -> String {
    let Font {
        has,
        url,
        sum,
        file,
    } = font;
    format!(
        r#"set -euo pipefail
if [ -n "$(fc-list '{has}' 2>/dev/null)" ]; then exit 0; fi
dir="${{XDG_DATA_HOME:-$HOME/.local/share}}/fonts/dcc"
mkdir -p "$dir"
cd "$dir"
exec 9>.lock
flock 9
{FETCH}fetch "{url}" "{sum}" "{file}"
fc-cache -f "$dir" >/dev/null 2>&1 || true
"#
    )
}

/// Only where the plain letters come out fixed-width, and until then: a
/// machine with fonts of its own answers right by itself. Removed first, so
/// its own answer is what is asked.
const LETTERS: &str = r#"set -euo pipefail
dir="${XDG_CONFIG_HOME:-$HOME/.config}/fontconfig/conf.d"
rule="$dir/50-dcc-letters.conf"
rm -f "$rule"
[ "$(fc-match -f '%{spacing}' sans-serif 2>/dev/null)" = 100 ] || exit 0
[ -n "$(fc-list 'Liberation Sans' 2>/dev/null)" ] || exit 0
mkdir -p "$dir"
cat > "$rule.part" <<'RULE'
<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<fontconfig>
  <alias><family>system-ui</family><prefer><family>Liberation Sans</family></prefer></alias>
  <alias><family>sans-serif</family><prefer><family>Liberation Sans</family></prefer></alias>
  <alias><family>serif</family><prefer><family>Liberation Serif</family></prefer></alias>
  <alias><family>monospace</family><prefer><family>Liberation Mono</family></prefer></alias>
</fontconfig>
RULE
mv -f "$rule.part" "$rule"
"#;

/// The fonts, once the browser is there.
pub async fn install(home: &Path) {
    if !ready(home) {
        return;
    }
    for font in FONTS {
        if let Err(message) = run_installer(&script(font)).await {
            eprintln!(
                "[DCC][machine-browser] {} not installed: {message}",
                font.file
            );
        }
    }
    if let Err(message) = run_installer(LETTERS).await {
        eprintln!("[DCC][machine-browser] letters not set: {message}");
    }
}

/// When DCC starts on a machine.
pub fn start() {
    if let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) {
        tokio::spawn(async move { install(&home).await });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_font_is_pinned_checked_and_the_users_own() {
        for font in FONTS {
            let commit = font.url.split('/').nth(5).unwrap();
            assert!(commit.len() == 40 && commit.chars().all(|c| c.is_ascii_hexdigit()));
            assert!(font.url.ends_with(&format!("/{}", font.file)));
            assert!(font.sum.len() == 64 && font.sum.chars().all(|c| c.is_ascii_hexdigit()));
            let script = script(font);
            assert!(script.contains("sha256sum -c") && script.contains("flock 9"));
            assert!(script.contains("${XDG_DATA_HOME:-$HOME/.local/share}/fonts/dcc"));
            assert!(!script.contains("sudo"));
            let parsed = std::process::Command::new("bash")
                .args(["-n", "-c", &script])
                .output()
                .unwrap();
            assert!(parsed.status.success());
        }
    }

    /// The script against a `fc-match` that answers `spacing`: whether the
    /// rule is there afterwards.
    fn rule_after(home: &Path, spacing: &str) -> bool {
        use std::os::unix::fs::PermissionsExt;
        let bin = home.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        for (name, answer) in [("fc-match", spacing), ("fc-list", "Liberation Sans")] {
            let tool = bin.join(name);
            std::fs::write(&tool, format!("#!/bin/sh\nprintf '%s' '{answer}'\n")).unwrap();
            std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let ran = std::process::Command::new("bash")
            .args(["-c", LETTERS])
            .env("HOME", home)
            .env_remove("XDG_CONFIG_HOME")
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .status()
            .unwrap();
        assert!(ran.success());
        home.join(".config/fontconfig/conf.d/50-dcc-letters.conf")
            .exists()
    }

    #[test]
    fn the_letters_rule_is_only_where_plain_text_comes_out_fixed_width() {
        let home = tempfile::tempdir().unwrap();
        assert!(!rule_after(home.path(), ""));
        assert!(rule_after(home.path(), "100"));
        // The machine got fonts of its own meanwhile: the rule leaves.
        assert!(!rule_after(home.path(), "0"));
    }
}
