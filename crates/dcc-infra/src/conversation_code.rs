//! Whether a conversation without a project already made code: when it did,
//! it is offered once to become a project.

use std::path::Path;

/// Looked at before giving up: no one waits for a whole `node_modules`.
const MAX_ENTRIES: usize = 2_000;

/// What others made, or a tool: not the conversation's code.
const NOT_ITS_OWN: [&str; 6] = [
    "node_modules",
    "target",
    "dist",
    "build",
    "venv",
    "__pycache__",
];

const CODE: [&str; 36] = [
    "astro", "c", "cc", "cpp", "cs", "css", "dart", "ex", "exs", "go", "h", "hpp", "html", "java",
    "js", "jsx", "kt", "lua", "mjs", "php", "ps1", "py", "r", "rb", "rs", "scala", "scss", "sh",
    "sql", "svelte", "swift", "tf", "ts", "tsx", "vue", "zig",
];

fn is_code(name: &str) -> bool {
    name.rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty())
        .is_some_and(|(_, kind)| CODE.contains(&kind.to_ascii_lowercase().as_str()))
}

pub fn has_code(root: &Path) -> bool {
    let mut folders = vec![root.to_path_buf()];
    let mut seen = 0;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            seen += 1;
            if seen > MAX_ENTRIES {
                return false;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            // A link counts as itself: nothing outside is looked at.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                if !name.starts_with('.') && !NOT_ITS_OWN.contains(&name.as_ref()) {
                    folders.push(entry.path());
                }
            } else if is_code(&name) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_or_a_program_is_code_and_a_sheet_is_not() {
        let root = tempfile::tempdir().unwrap();
        let write = |path: &str| {
            let path = root.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x").unwrap();
        };
        for other in [
            "clientes.csv",
            "notas.md",
            "sem-extensao",
            ".js",
            ".git/hooks/a.py",
            "node_modules/x/index.js",
        ] {
            write(other);
        }
        assert!(!has_code(root.path()));
        write("site/Index.HTML");
        assert!(has_code(root.path()));
        assert!(!has_code(&root.path().join("gone")));
    }
}
