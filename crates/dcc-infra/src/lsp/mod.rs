//! Language servers for the editor (B6): the wire, where each server is,
//! and a connection that keeps one talking. Which servers run and when is
//! the app's to decide.

mod client;
mod complete;
mod diagnostic;
#[doc(hidden)]
pub mod fake;
mod install;
mod navigate;
mod position;
mod servers;
mod transport;

pub use client::{Connection, ServerEvent};
pub use complete::{
    parse_completions, plain_snippet, CompletionItem, CompletionKind, Completions, TextEdit, Trigger,
};
pub use diagnostic::{Diagnostic, Position, Range, Severity};
pub use navigate::{parse_hover, parse_locations, Hover, Location, ASK_TIMEOUT};
pub use install::{child_path, install, installed_version, memory_of, npm_package};
pub use position::{byte_of, column_of, path_to_uri, uri_to_path, Encoding};
pub use servers::{dcc_lsp_dir, find_server, Language, ServerCommand};
pub use transport::{read_message, write_message};
