//! Which language a file is, and where its server is: the project's own
//! (`node_modules/.bin`), then what DCC installed (`~/.dcc/lsp`), then the
//! person's (PATH, `~/.cargo/bin`, `~/go/bin`). Nothing is installed here.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Language {
    TypeScript,
    Rust,
    Python,
    Go,
}

impl Language {
    pub const ALL: [Language; 4] = [Self::TypeScript, Self::Rust, Self::Python, Self::Go];

    /// The language of a file, by its extension.
    pub fn of_path(path: &str) -> Option<Self> {
        let extension = Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
        Some(match extension.as_str() {
            "ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs" => Self::TypeScript,
            "rs" => Self::Rust,
            "py" | "pyi" => Self::Python,
            "go" => Self::Go,
            _ => return None,
        })
    }

    /// The `languageId` a document opens with.
    pub fn document_id(path: &str) -> &'static str {
        let extension = Path::new(path)
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match extension.as_str() {
            "ts" | "mts" | "cts" => "typescript",
            "tsx" => "typescriptreact",
            "js" | "mjs" | "cjs" => "javascript",
            "jsx" => "javascriptreact",
            "rs" => "rust",
            "py" | "pyi" => "python",
            "go" => "go",
            _ => "plaintext",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::TypeScript => "TypeScript",
            Self::Rust => "Rust",
            Self::Python => "Python",
            Self::Go => "Go",
        }
    }

    /// The language a `key` names (`typescript`).
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|language| language.key() == key)
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::TypeScript => "typescript",
            Self::Rust => "rust",
            Self::Python => "python",
            Self::Go => "go",
        }
    }

    /// The servers tried, in order: program and its arguments.
    fn candidates(self) -> &'static [(&'static str, &'static [&'static str])] {
        match self {
            Self::TypeScript => &[
                ("vtsls", &["--stdio"]),
                ("typescript-language-server", &["--stdio"]),
            ],
            Self::Rust => &[("rust-analyzer", &[])],
            Self::Python => &[
                ("pyright-langserver", &["--stdio"]),
                ("basedpyright-langserver", &["--stdio"]),
            ],
            Self::Go => &[("gopls", &[])],
        }
    }

    /// The command that installs the server where DCC does not.
    pub fn install_hint(self) -> Option<&'static str> {
        match self {
            Self::Rust => Some("rustup component add rust-analyzer"),
            Self::Go => Some("go install golang.org/x/tools/gopls@latest"),
            Self::TypeScript | Self::Python => None,
        }
    }

    /// Rust's server takes over a gigabyte: fewer run at once.
    pub fn heavy(self) -> bool {
        self == Self::Rust
    }
}

/// A server found on this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// The server's name, as the strip says it (`rust-analyzer`).
    pub name: String,
}

/// Where DCC keeps the servers it installs.
pub fn dcc_lsp_dir() -> Option<PathBuf> {
    home().map(|home| home.join(".dcc").join("lsp"))
}

pub(crate) fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
}

fn search_dirs(root: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![root.join("node_modules").join(".bin")];
    if let Some(own) = dcc_lsp_dir() {
        dirs.push(own.join("node_modules").join(".bin"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    if let Some(home) = home() {
        dirs.push(home.join(".cargo").join("bin"));
        dirs.push(home.join("go").join("bin"));
    }
    dirs.push(PathBuf::from("/opt/homebrew/bin"));
    dirs.push(PathBuf::from("/usr/local/bin"));
    dirs
}

/// rustup puts a `rust-analyzer` in `~/.cargo/bin` that only fails when the
/// component is missing; it has to answer before it counts.
fn answers(program: &Path) -> bool {
    Command::new(program)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// The language's server for a checkout at `root`, or none.
pub fn find_server(language: Language, root: &Path) -> Option<ServerCommand> {
    let dirs = search_dirs(root);
    for (name, args) in language.candidates() {
        for dir in &dirs {
            let program = dir.join(name);
            if !program.is_file() {
                continue;
            }
            if language == Language::Rust && !answers(&program) {
                continue;
            }
            return Some(ServerCommand {
                program,
                args: args.iter().map(|arg| arg.to_string()).collect(),
                name: name.to_string(),
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_says_its_language_and_document_id() {
        assert_eq!(Language::of_path("src/a.tsx"), Some(Language::TypeScript));
        assert_eq!(Language::of_path("lib.RS"), Some(Language::Rust));
        assert_eq!(Language::of_path("x/y.pyi"), Some(Language::Python));
        assert_eq!(Language::of_path("main.go"), Some(Language::Go));
        assert_eq!(Language::of_path("README.md"), None);
        assert_eq!(Language::of_path("Makefile"), None);
        assert_eq!(Language::document_id("a.jsx"), "javascriptreact");
        assert_eq!(Language::document_id("a.mts"), "typescript");
    }

    #[test]
    fn the_project_server_comes_before_the_rest() {
        let root = std::env::temp_dir().join(format!("dcc-lsp-find-{}", std::process::id()));
        let bin = root.join("node_modules").join(".bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("typescript-language-server"), "").unwrap();
        let found = find_server(Language::TypeScript, &root).unwrap();
        // vtsls comes first, but only if one is installed somewhere.
        if found.name == "typescript-language-server" {
            assert_eq!(found.program, bin.join("typescript-language-server"));
            assert_eq!(found.args, vec!["--stdio".to_string()]);
        }
        std::fs::remove_dir_all(&root).ok();
    }
}
