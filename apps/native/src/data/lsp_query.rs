//! The editor asking a file's server about a place in it (hover, go to
//! definition). The hub only hands out the server, with the text as typed
//! now sent first; the question itself waits off the main thread.

use std::sync::Arc;
use std::time::Instant;

use dcc_infra::lsp::{Connection, Encoding, Language};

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

/// The checkout's path of a file a server names; none outside the checkout.
pub fn path_in(root: &str, uri: &str) -> Option<String> {
    relative(root, uri)
}
