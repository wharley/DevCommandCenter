//! Asking the server about a place in a file: what the symbol there is
//! (`textDocument/hover`) and where it is defined (`textDocument/definition`).

use std::time::Duration;

use serde_json::{json, Value};

use super::client::Connection;
use super::diagnostic::{range, Position, Range};

/// The server's word on a symbol: its signature (a code block) and its
/// documentation (markdown), both optional.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hover {
    /// The first code block: its language tag and its text.
    pub code: Option<(String, String)>,
    /// Everything else, as markdown.
    pub doc: String,
    /// The stretch the answer is about.
    pub range: Option<Range>,
}

impl Hover {
    pub fn is_empty(&self) -> bool {
        self.code.is_none() && self.doc.trim().is_empty()
    }
}

/// A place in a file the server names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub uri: String,
    pub range: Range,
}

/// How long the editor waits for an answer.
pub const ASK_TIMEOUT: Duration = Duration::from_secs(5);

fn params(uri: &str, at: Position) -> Value {
    json!({
        "textDocument": {"uri": uri},
        "position": {"line": at.line, "character": at.character}
    })
}

/// `MarkupContent`, a `MarkedString` or a list of them, as one markdown text.
pub(super) fn markdown_of(contents: &Value) -> String {
    match contents {
        Value::String(text) => text.clone(),
        Value::Array(items) => items
            .iter()
            .map(markdown_of)
            .filter(|text| !text.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n\n"),
        Value::Object(object) => {
            let value = object.get("value").and_then(Value::as_str).unwrap_or("");
            match object.get("language").and_then(Value::as_str) {
                // A `MarkedString` with a language is a code block.
                Some(language) => format!("```{language}\n{value}\n```"),
                // `MarkupContent`, markdown or plain text.
                None => value.to_string(),
            }
        }
        _ => String::new(),
    }
}

/// Splits the first fenced block off the markdown.
fn split_code(markdown: &str) -> (Option<(String, String)>, String) {
    let mut lines = markdown.lines().peekable();
    let mut before = Vec::new();
    while let Some(line) = lines.next() {
        let trimmed = line.trim_start();
        if let Some(tag) = trimmed.strip_prefix("```") {
            let mut code = Vec::new();
            for inner in lines.by_ref() {
                if inner.trim_start().starts_with("```") {
                    break;
                }
                code.push(inner);
            }
            let rest: Vec<&str> = lines.collect();
            let doc = before
                .into_iter()
                .chain(rest)
                .collect::<Vec<_>>()
                .join("\n");
            return (Some((tag.trim().to_string(), code.join("\n"))), tidy(&doc));
        }
        before.push(line);
    }
    (None, tidy(markdown))
}

/// No rules (`---`) or blank lines at the ends.
fn tidy(doc: &str) -> String {
    let lines: Vec<&str> = doc.lines().collect();
    let keep = |line: &&str| {
        let trimmed = line.trim();
        !trimmed.is_empty() && trimmed != "---" && trimmed != "***"
    };
    let first = lines.iter().position(keep);
    let last = lines.iter().rposition(keep);
    match (first, last) {
        (Some(first), Some(last)) => lines[first..=last].join("\n"),
        _ => String::new(),
    }
}

pub fn parse_hover(value: &Value) -> Option<Hover> {
    let contents = value.get("contents")?;
    let (code, doc) = split_code(&markdown_of(contents));
    let hover = Hover {
        code,
        doc,
        range: value.get("range").and_then(range),
    };
    (!hover.is_empty()).then_some(hover)
}

/// `Location`, `Location[]` or `LocationLink[]`.
pub fn parse_locations(value: &Value) -> Vec<Location> {
    let one = |item: &Value| -> Option<Location> {
        if let Some(uri) = item.get("targetUri").and_then(Value::as_str) {
            let at = item
                .get("targetSelectionRange")
                .or_else(|| item.get("targetRange"))
                .and_then(range)?;
            return Some(Location {
                uri: uri.to_string(),
                range: at,
            });
        }
        Some(Location {
            uri: item.get("uri")?.as_str()?.to_string(),
            range: range(item.get("range")?)?,
        })
    };
    match value {
        Value::Array(items) => items.iter().filter_map(one).collect(),
        Value::Object(_) => one(value).into_iter().collect(),
        _ => Vec::new(),
    }
}

impl Connection {
    /// What the symbol at `at` is; `Ok(None)` when the server has nothing.
    pub fn hover(&self, uri: &str, at: Position) -> Result<Option<Hover>, String> {
        let answer = self.request_blocking("textDocument/hover", params(uri, at), ASK_TIMEOUT)?;
        Ok(parse_hover(&answer))
    }

    /// Where the symbol at `at` is defined (several for overloads).
    pub fn definition(&self, uri: &str, at: Position) -> Result<Vec<Location>, String> {
        let answer =
            self.request_blocking("textDocument/definition", params(uri, at), ASK_TIMEOUT)?;
        Ok(parse_locations(&answer))
    }

    /// Every place that names the symbol at `at`, its declaration included.
    pub fn references(&self, uri: &str, at: Position) -> Result<Vec<Location>, String> {
        let mut asked = params(uri, at);
        asked["context"] = json!({"includeDeclaration": true});
        let answer = self.request_blocking("textDocument/references", asked, ASK_TIMEOUT)?;
        Ok(parse_locations(&answer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_markdown_hover_splits_into_signature_and_doc() {
        let hover = parse_hover(&json!({
            "contents": {"kind": "markdown", "value":
                "```typescript\nconst useBillingStatus: UseBoundStore<State>\n```\n---\nSe a loja está travada.\n\n*@param* `id`"},
            "range": {"start": {"line": 3, "character": 6}, "end": {"line": 3, "character": 22}}
        }))
        .unwrap();
        assert_eq!(
            hover.code,
            Some((
                "typescript".into(),
                "const useBillingStatus: UseBoundStore<State>".into()
            ))
        );
        assert_eq!(hover.doc, "Se a loja está travada.\n\n*@param* `id`");
        assert_eq!(hover.range.unwrap().start.character, 6);
    }

    #[test]
    fn marked_strings_and_lists_read_as_one_answer() {
        let hover = parse_hover(&json!({"contents": [
            {"language": "rust", "value": "fn main()"},
            "Runs the program."
        ]}))
        .unwrap();
        assert_eq!(hover.code, Some(("rust".into(), "fn main()".into())));
        assert_eq!(hover.doc, "Runs the program.");
        assert!(parse_hover(&json!({"contents": ""})).is_none());
        assert!(parse_hover(&Value::Null).is_none());
    }

    #[test]
    fn every_shape_of_definition_answer_gives_locations() {
        let at = json!({"start": {"line": 1, "character": 2}, "end": {"line": 1, "character": 5}});
        let single = parse_locations(&json!({"uri": "file:///a.ts", "range": at}));
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].range.start.line, 1);
        let links = parse_locations(&json!([{
            "targetUri": "file:///b.ts",
            "targetRange": {"start": {"line": 0, "character": 0}, "end": {"line": 9, "character": 0}},
            "targetSelectionRange": at
        }]));
        assert_eq!(links[0].uri, "file:///b.ts");
        assert_eq!(links[0].range.start.character, 2);
        assert!(parse_locations(&Value::Null).is_empty());
    }

    #[test]
    fn the_server_answers_hover_and_definition() {
        let (connection, seen) = super::super::fake::connect(|_| {});
        connection.initialize(std::path::Path::new("/tmp")).unwrap();
        let at = Position {
            line: 2,
            character: 4,
        };
        let hover = connection.hover("file:///tmp/a.ts", at).unwrap().unwrap();
        assert_eq!(hover.code, Some(("ts".into(), "const it: number".into())));
        assert_eq!(hover.doc, "A fake symbol.");
        let found = connection.definition("file:///tmp/a.ts", at).unwrap();
        assert_eq!(found[0].uri, "file:///tmp/a.ts");
        assert_eq!(found[0].range.start.line, 0);
        assert!(seen
            .lock()
            .unwrap()
            .contains(&"textDocument/definition".to_string()));
    }

    #[test]
    fn the_server_answers_references_with_the_declaration() {
        let (connection, seen) = super::super::fake::connect(|_| {});
        connection.initialize(std::path::Path::new("/tmp")).unwrap();
        let at = Position {
            line: 2,
            character: 4,
        };
        let found = connection.references("file:///tmp/a.ts", at).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[1].range.start.line, 2);
        assert!(seen
            .lock()
            .unwrap()
            .contains(&"textDocument/references".to_string()));
    }
}
