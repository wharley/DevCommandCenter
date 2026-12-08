//! The editor asking a file's server about a place in it (hover, go to
//! definition, references). The hub only hands out the server, with the
//! text as typed now sent first; the question itself waits off the main
//! thread. Also what every server of a checkout says is wrong (Problemas).

use std::sync::Arc;
use std::time::Instant;

use dcc_infra::lsp::{Connection, Diagnostic, Encoding, Language, Severity};

use super::{LspHub, relative, uri};

/// A running server to ask about one file.
#[derive(Clone)]
pub struct Asking {
    pub connection: Arc<Connection>,
    pub uri: String,
    pub encoding: Encoding,
}

impl LspHub {
    /// The server to ask about `path` (open in the editor), once it runs.
    pub fn asking(&mut self, root: &str, path: &str, text: &str) -> Option<Asking> {
        self.change(root, path, text);
        let language = Language::of_path(path)?;
        let server = self.servers.get_mut(&(root.to_string(), language))?;
        if !server.docs.contains_key(path) {
            return None;
        }
        let connection = server.connection.clone()?;
        server.last_used = Instant::now();
        Some(Asking {
            connection,
            uri: uri(root, path),
            encoding: server.encoding,
        })
    }
}

/// What a server says is wrong in one file of the checkout.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub path: String,
    pub language: Language,
    pub encoding: Encoding,
    pub diagnostic: Diagnostic,
}

impl LspHub {
    /// Every problem the checkout's servers know of, by file and line.
    /// Hints (faded code elsewhere) stay out, as in the editor.
    pub fn problems(&self, root: &str) -> Vec<Problem> {
        let mut problems: Vec<Problem> = self
            .servers
            .iter()
            .filter(|((at, _), _)| at == root)
            .flat_map(|((_, language), server)| {
                server.diagnostics.iter().flat_map(move |(path, items)| {
                    items
                        .iter()
                        .filter(|item| item.severity != Severity::Hint)
                        .map(move |diagnostic| Problem {
                            path: path.clone(),
                            language: *language,
                            encoding: server.encoding,
                            diagnostic: diagnostic.clone(),
                        })
                })
            })
            .collect();
        problems.sort_by(|a, b| {
            (
                &a.path,
                a.diagnostic.range.start.line,
                a.diagnostic.range.start.character,
            )
                .cmp(&(
                    &b.path,
                    b.diagnostic.range.start.line,
                    b.diagnostic.range.start.character,
                ))
        });
        problems
    }
}

/// The checkout's path of a file a server names; none outside the checkout.
pub fn path_in(root: &str, uri: &str) -> Option<String> {
    relative(root, uri)
}
