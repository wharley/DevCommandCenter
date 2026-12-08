//! Completing what is typed (`textDocument/completion`): the server's
//! items with their kind, detail and documentation, and the edit each one
//! makes. Many servers only fill in the documentation (and an import to
//! add) when asked about one item (`completionItem/resolve`).

use serde_json::{json, Value};

use super::client::Connection;
use super::diagnostic::{range, Position, Range};
use super::navigate::{markdown_of, ASK_TIMEOUT};

/// What an item is, as the menu's badge tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompletionKind {
    Function,
    Field,
    Variable,
    Constant,
    Type,
    Module,
    Keyword,
    Snippet,
    Other,
}

impl CompletionKind {
    /// `CompletionItemKind`, folded into what reads apart in a menu.
    pub fn from_lsp(kind: u64) -> Self {
        match kind {
            2..=4 => Self::Function,
            5 | 10 | 23 => Self::Field,
            6 => Self::Variable,
            12 | 20 | 21 => Self::Constant,
            7 | 8 | 13 | 22 | 25 => Self::Type,
            9 | 17 | 19 => Self::Module,
            14 => Self::Keyword,
            15 => Self::Snippet,
            _ => Self::Other,
        }
    }
}

/// One replacement the server asks for (an import, say).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    pub range: Range,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompletionItem {
    pub label: String,
    pub kind: CompletionKind,
    /// The type or signature (often only after resolving).
    pub detail: Option<String>,
    /// Shown at the row's right when there is no detail (an import's module).
    pub description: Option<String>,
    /// Markdown.
    pub doc: String,
    /// What the typed word is matched against.
    pub filter: String,
    /// The server's order.
    pub sort: String,
    pub preselect: bool,
    /// The text that goes in, a snippet's markers taken out.
    pub insert: String,
    /// Where the caret ends inside `insert` (bytes); the end when `None`.
    pub caret: Option<usize>,
    /// The stretch `insert` replaces (its end is the caret when asked).
    pub range: Option<Range>,
    pub additional: Vec<TextEdit>,
    /// The item as the server sent it, to resolve it.
    pub raw: Value,
    pub resolved: bool,
}

impl CompletionItem {
    /// The server may still have more to say about it.
    pub fn needs_resolve(&self) -> bool {
        !self.resolved && self.raw.get("data").is_some()
    }

    /// Adds what resolving it brought.
    pub fn merge(&mut self, resolved: CompletionItem) {
        if resolved.detail.is_some() {
            self.detail = resolved.detail;
        }
        if !resolved.doc.trim().is_empty() {
            self.doc = resolved.doc;
        }
        if !resolved.additional.is_empty() {
            self.additional = resolved.additional;
        }
        self.resolved = true;
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Completions {
    pub items: Vec<CompletionItem>,
    /// Typing more should ask again (the list was cut short).
    pub incomplete: bool,
}

/// Why the editor asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// Typing a name, or ⌃Space.
    Invoked,
    /// A character like `.`.
    Character(char),
    /// The last list was incomplete.
    Incomplete,
}

/// A snippet as plain text: placeholders keep their text, choices their
/// first option, variables go; the caret goes to `$0`, else `$1`.
pub fn plain_snippet(snippet: &str) -> (String, Option<usize>) {
    let mut out = String::new();
    let (mut first, mut last) = (None, None);
    let chars: Vec<char> = snippet.chars().collect();
    let mut i = 0;
    let mut depth = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\\' && i + 1 < chars.len() && matches!(chars[i + 1], '$' | '}' | '\\') {
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if ch == '}' && depth > 0 {
            depth -= 1;
            i += 1;
            continue;
        }
        if ch != '$' {
            out.push(ch);
            i += 1;
            continue;
        }
        let mut mark = |number: u32, at: usize| match number {
            0 => last = last.or(Some(at)),
            1 => first = first.or(Some(at)),
            _ => {}
        };
        let digits = |from: usize| -> (u32, usize) {
            let end = (from..chars.len())
                .find(|&j| !chars[j].is_ascii_digit())
                .unwrap_or(chars.len());
            let number = chars[from..end].iter().collect::<String>();
            (number.parse().unwrap_or(u32::MAX), end)
        };
        match chars.get(i + 1) {
            Some(next) if next.is_ascii_digit() => {
                let (number, end) = digits(i + 1);
                mark(number, out.len());
                i = end;
            }
            Some('{') if chars.get(i + 2).is_some_and(char::is_ascii_digit) => {
                let (number, end) = digits(i + 2);
                mark(number, out.len());
                match chars.get(end) {
                    Some(':') => {
                        depth += 1;
                        i = end + 1;
                    }
                    Some('|') => {
                        let close = (end + 1..chars.len()).find(|&j| chars[j] == '|');
                        let options: String = chars[end + 1..close.unwrap_or(chars.len())]
                            .iter()
                            .collect();
                        out.push_str(options.split(',').next().unwrap_or(""));
                        i = close.map_or(chars.len(), |j| j + 2);
                    }
                    _ => i = end + 1,
                }
            }
            Some('{') => {
                // `${VAR}` or `${VAR:default}`: the default stays.
                let end = (i + 2..chars.len())
                    .find(|&j| !(chars[j].is_alphanumeric() || chars[j] == '_'))
                    .unwrap_or(chars.len());
                if chars.get(end) == Some(&':') {
                    depth += 1;
                    i = end + 1;
                } else {
                    i = end + 1;
                }
            }
            Some(next) if next.is_alphabetic() || *next == '_' => {
                i = (i + 1..chars.len())
                    .find(|&j| !(chars[j].is_alphanumeric() || chars[j] == '_'))
                    .unwrap_or(chars.len());
            }
            _ => {
                out.push('$');
                i += 1;
            }
        }
    }
    (out, last.or(first))
}

fn text_edit(value: &Value) -> Option<TextEdit> {
    Some(TextEdit {
        range: range(value.get("range")?)?,
        text: value.get("newText")?.as_str()?.to_string(),
    })
}

/// `Range` or `InsertReplaceEdit`'s two: the insert one.
fn edit_range(value: &Value) -> Option<Range> {
    range(value).or_else(|| value.get("insert").and_then(range))
}

fn parse_item(value: &Value, defaults: &Value) -> Option<CompletionItem> {
    let label = value.get("label")?.as_str()?.to_string();
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_string);
    let edit = value.get("textEdit");
    let raw_insert = edit
        .and_then(|edit| edit.get("newText"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| text("insertText"))
        .or_else(|| {
            // An item that only takes the defaults' range uses `textEditText`.
            text("textEditText")
        })
        .unwrap_or_else(|| label.clone());
    let format = value
        .get("insertTextFormat")
        .or_else(|| defaults.get("insertTextFormat"))
        .and_then(Value::as_u64);
    let (insert, caret) = if format == Some(2) {
        plain_snippet(&raw_insert)
    } else {
        (raw_insert, None)
    };
    let range = edit
        .and_then(|edit| edit_range(edit.get("range").unwrap_or(edit)))
        .or_else(|| defaults.get("editRange").and_then(edit_range));
    let details = value.get("labelDetails");
    let detail = text("detail").filter(|detail| !detail.trim().is_empty());
    let description = details
        .and_then(|details| details.get("description"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|text| !text.is_empty());
    let mut raw = value.clone();
    if raw.get("data").is_none() {
        if let Some(data) = defaults.get("data") {
            raw["data"] = data.clone();
        }
    }
    Some(CompletionItem {
        kind: CompletionKind::from_lsp(value.get("kind").and_then(Value::as_u64).unwrap_or(1)),
        detail,
        description,
        doc: value
            .get("documentation")
            .map(markdown_of)
            .unwrap_or_default(),
        filter: text("filterText").unwrap_or_else(|| label.clone()),
        sort: text("sortText").unwrap_or_else(|| label.clone()),
        preselect: value
            .get("preselect")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        insert,
        caret,
        range,
        additional: value
            .get("additionalTextEdits")
            .and_then(Value::as_array)
            .map(|edits| edits.iter().filter_map(text_edit).collect())
            .unwrap_or_default(),
        raw,
        resolved: false,
        label,
    })
}

/// `CompletionItem[]`, `CompletionList` or nothing.
pub fn parse_completions(value: &Value) -> Completions {
    let empty = json!({});
    let (items, incomplete, defaults) = match value {
        Value::Array(items) => (items.as_slice(), false, &empty),
        Value::Object(list) => (
            list.get("items")
                .and_then(Value::as_array)
                .map_or(&[][..], Vec::as_slice),
            list.get("isIncomplete")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            list.get("itemDefaults").unwrap_or(&empty),
        ),
        _ => (&[][..], false, &empty),
    };
    Completions {
        items: items
            .iter()
            .filter_map(|value| parse_item(value, defaults))
            .collect(),
        incomplete,
    }
}

impl Connection {
    /// What could go at `at`.
    pub fn completion(
        &self,
        uri: &str,
        at: Position,
        trigger: Trigger,
    ) -> Result<Completions, String> {
        let context = match trigger {
            Trigger::Invoked => json!({"triggerKind": 1}),
            Trigger::Character(ch) => json!({"triggerKind": 2, "triggerCharacter": ch.to_string()}),
            Trigger::Incomplete => json!({"triggerKind": 3}),
        };
        let params = json!({
            "textDocument": {"uri": uri},
            "position": {"line": at.line, "character": at.character},
            "context": context
        });
        let answer = self.request_blocking("textDocument/completion", params, ASK_TIMEOUT)?;
        Ok(parse_completions(&answer))
    }

    /// The rest of one item: documentation, detail, edits to add.
    pub fn resolve_completion(&self, item: &CompletionItem) -> Result<CompletionItem, String> {
        let answer =
            self.request_blocking("completionItem/resolve", item.raw.clone(), ASK_TIMEOUT)?;
        parse_item(&answer, &json!({})).ok_or_else(|| "no item".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_takes_its_defaults_and_keeps_the_order_key() {
        let list = parse_completions(&json!({
            "isIncomplete": true,
            "itemDefaults": {
                "editRange": {"start": {"line": 2, "character": 4}, "end": {"line": 2, "character": 7}},
                "data": {"file": "a.ts"}
            },
            "items": [
                {"label": "canManage", "kind": 10, "sortText": "11"},
                {"label": "cancel", "kind": 2, "detail": "(id) => Promise",
                 "labelDetails": {"description": "./api"},
                 "documentation": {"kind": "markdown", "value": "Cancels."}}
            ]
        }));
        assert!(list.incomplete);
        let first = &list.items[0];
        assert_eq!(first.kind, CompletionKind::Field);
        assert_eq!(first.sort, "11");
        assert_eq!(first.insert, "canManage");
        assert_eq!(first.range.unwrap().start.character, 4);
        assert!(first.needs_resolve());
        let second = &list.items[1];
        assert_eq!(second.kind, CompletionKind::Function);
        assert_eq!(second.detail.as_deref(), Some("(id) => Promise"));
        assert_eq!(second.description.as_deref(), Some("./api"));
        assert_eq!(second.doc, "Cancels.");
    }

    #[test]
    fn an_insert_replace_edit_uses_its_insert_range() {
        let list = parse_completions(&json!([{
            "label": "push", "kind": 2,
            "textEdit": {"newText": "push",
                "insert": {"start": {"line": 0, "character": 3}, "end": {"line": 0, "character": 5}},
                "replace": {"start": {"line": 0, "character": 3}, "end": {"line": 0, "character": 9}}}
        }]));
        let range = list.items[0].range.unwrap();
        assert_eq!((range.start.character, range.end.character), (3, 5));
    }

    #[test]
    fn snippets_read_as_their_text_with_the_caret_inside() {
        assert_eq!(plain_snippet("log($1)$0"), ("log()".into(), Some(5)));
        assert_eq!(
            plain_snippet("fn ${1:name}()"),
            ("fn name()".into(), Some(3))
        );
        assert_eq!(
            plain_snippet("${1|let,const|} x"),
            ("let x".into(), Some(0))
        );
        assert_eq!(
            plain_snippet("a \\$b ${TM_FILENAME}"),
            ("a $b ".into(), None)
        );
        assert_eq!(plain_snippet("price: $"), ("price: $".into(), None));
    }

    #[test]
    fn the_server_completes_and_resolves_one_item() {
        let (connection, seen) = super::super::fake::connect(|_| {});
        connection.initialize(std::path::Path::new("/tmp")).unwrap();
        let at = Position {
            line: 0,
            character: 3,
        };
        let list = connection
            .completion("file:///tmp/a.ts", at, Trigger::Character('.'))
            .unwrap();
        assert_eq!(list.items.len(), 4);
        let cancel = list
            .items
            .iter()
            .find(|item| item.label == "cancelSubscription")
            .unwrap();
        assert_eq!(cancel.kind, CompletionKind::Function);
        let resolved = connection.resolve_completion(cancel).unwrap();
        assert_eq!(
            resolved.detail.as_deref(),
            Some("(property) cancelSubscription: boolean")
        );
        assert_eq!(resolved.additional.len(), 1);
        let seen = seen.lock().unwrap();
        assert!(seen.contains(&"textDocument/completion".to_string()));
        assert!(seen.contains(&"completionItem/resolve".to_string()));
    }

    #[test]
    fn resolving_fills_in_what_was_missing() {
        let mut item = parse_completions(&json!([{"label": "a", "data": 1}])).items[0].clone();
        let resolved = parse_completions(&json!([{
            "label": "a", "detail": "(property) a: boolean",
            "documentation": "Whether.",
            "additionalTextEdits": [{"newText": "import a;\n",
                "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}}]
        }]))
        .items[0]
            .clone();
        item.merge(resolved);
        assert!(item.resolved && !item.needs_resolve());
        assert_eq!(item.detail.as_deref(), Some("(property) a: boolean"));
        assert_eq!(item.doc, "Whether.");
        assert_eq!(item.additional[0].text, "import a;\n");
    }
}
