//! Conversations a person already had with Claude Code and Codex in a
//! folder, read from their local logs, for DCC's plugin to put in the
//! project's memory the first time it runs there. Of each turn, only what
//! the person typed and the agent's final answer; only sessions a person
//! drove (Claude Code's app, terminal or IDE; Codex's app, terminal or IDE),
//! not those a program ran: DCC's tasks are in the memory already, and
//! `claude -p` or `codex exec` runs are scripts.

mod claude;
mod codex;

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use dcc_core::domain::usage_logs::Via;

use crate::usage_logs::{codex_via, discover, Resolver};

/// The most turns brought from one folder, the most recent sessions first.
const MAX_TURNS: usize = 3_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastTurn {
    pub prompt: String,
    pub response: Option<String>,
    pub at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PastSession {
    /// `claude-code` or `codex`, as the plugin's own turns say.
    pub agent: &'static str,
    pub session_id: String,
    pub cwd: String,
    pub modified: SystemTime,
    pub turns: Vec<PastTurn>,
}

/// The sessions a person had in `checkout` (or a folder in it), except those
/// `skip` names (by session id), with the most recent first.
pub fn in_folder(
    checkout: &Path,
    dcc_db: Option<&Path>,
    skip: &dyn Fn(&str) -> bool,
) -> Vec<PastSession> {
    let (sources, hints) = discover(dcc_db);
    let resolver = Resolver::new(hints);
    let root = checkout.to_string_lossy().to_string();
    let mut sessions = Vec::new();

    let prefix = claude_folder_name(&root);
    for projects in &sources.claude {
        for folder in children(projects) {
            let named = folder
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(&prefix));
            if !named {
                continue;
            }
            for file in children(&folder).into_iter().filter(|file| is_log(file)) {
                let Some(log) = claude::read(&file) else {
                    continue;
                };
                let by_person = matches!(
                    resolver.claude_via(&log.entrypoint, &log.session_id, &log.cwd),
                    Via::Cli | Via::Desktop | Via::Ide
                );
                if by_person && under(&log.cwd, &root) && !skip(&log.session_id) {
                    sessions.push(session("claude-code", log, &file));
                }
            }
        }
    }

    for dir in &sources.codex {
        let mut files = Vec::new();
        logs_in(dir, &mut files);
        for file in files {
            let Some(meta) = codex::meta(&file) else {
                continue;
            };
            let by_person = !meta.spawned
                && matches!(
                    codex_via(&meta.originator, &meta.source),
                    Via::Cli | Via::Desktop | Via::Ide | Via::Tui
                );
            if !by_person || !under(&meta.cwd, &root) || skip(&meta.session_id) {
                continue;
            }
            if let Some(log) = codex::read(&file, meta) {
                sessions.push(session("codex", log, &file));
            }
        }
    }

    sessions.retain(|session| !session.turns.is_empty());
    sessions.sort_by(|a, b| b.modified.cmp(&a.modified));
    let mut left = MAX_TURNS;
    sessions
        .into_iter()
        .take_while(|session| {
            let fits = left > 0;
            left = left.saturating_sub(session.turns.len());
            fits
        })
        .collect()
}

/// What one log said, before it is a `PastSession`.
struct Log {
    session_id: String,
    cwd: String,
    entrypoint: String,
    turns: Vec<PastTurn>,
}

fn session(agent: &'static str, log: Log, file: &Path) -> PastSession {
    PastSession {
        agent,
        session_id: log.session_id,
        cwd: log.cwd,
        modified: std::fs::metadata(file)
            .and_then(|meta| meta.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH),
        turns: log.turns,
    }
}

/// Claude Code keeps a folder's sessions in `projects/<folder>`, the path
/// with every other character than a letter or digit made `-`.
fn claude_folder_name(path: &str) -> String {
    path.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

fn under(path: &str, root: &str) -> bool {
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('/') || rest.starts_with('\\'))
}

fn children(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default()
}

fn is_log(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "jsonl") && path.is_file()
}

/// Codex keeps sessions in `sessions/<year>/<month>/<day>/`.
fn logs_in(dir: &Path, files: &mut Vec<PathBuf>) {
    for path in children(dir) {
        if path.is_dir() {
            logs_in(&path, files);
        } else if is_log(&path) {
            files.push(path);
        }
    }
}

/// Text the host put in the person's place: its context blocks
/// (`<environment_context>`, `<command-name>`, `<system-reminder>`, a task's
/// notification) and the instructions it reads from the project.
fn typed_by_person(text: &str) -> bool {
    let text = text.trim_start();
    !text.is_empty()
        && !text.starts_with('<')
        && !text.starts_with("# AGENTS.md instructions")
        && !text.starts_with("Caveat: The messages below were generated")
}

#[cfg(test)]
mod tests;
