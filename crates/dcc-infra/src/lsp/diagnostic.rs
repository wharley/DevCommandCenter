//! What a server says is wrong in a file (`textDocument/publishDiagnostics`).

use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Range {
    pub start: Position,
    pub end: Position,
}

/// Worst first, as the server numbers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Error = 1,
    Warning = 2,
    Information = 3,
    Hint = 4,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub range: Range,
    pub severity: Severity,
    pub message: String,
    /// `ts2322`, `E0308`.
    pub code: Option<String>,
    /// `typescript`, `rustc`.
    pub source: Option<String>,
}

fn position(value: &Value) -> Option<Position> {
    Some(Position {
        line: value.get("line")?.as_u64()? as u32,
        character: value.get("character")?.as_u64()? as u32,
    })
}

pub(crate) fn range(value: &Value) -> Option<Range> {
    Some(Range {
        start: position(value.get("start")?)?,
        end: position(value.get("end")?)?,
    })
}

impl Diagnostic {
    pub fn from_value(value: &Value) -> Option<Self> {
        let severity = match value.get("severity").and_then(Value::as_u64) {
            Some(2) => Severity::Warning,
            Some(3) => Severity::Information,
            Some(4) => Severity::Hint,
            // No severity: the client decides, and an error is safest.
            _ => Severity::Error,
        };
        let code = match value.get("code") {
            Some(Value::String(code)) => Some(code.clone()),
            Some(Value::Number(code)) => Some(code.to_string()),
            _ => None,
        };
        Some(Self {
            range: range(value.get("range")?)?,
            severity,
            message: value.get("message")?.as_str()?.to_string(),
            code,
            source: value
                .get("source")
                .and_then(Value::as_str)
                .map(str::to_string),
        })
    }

    /// `ts2322` as TypeScript says it, with its source's prefix.
    pub fn code_label(&self) -> Option<String> {
        let code = self.code.as_ref()?;
        let numeric = code.chars().all(|ch| ch.is_ascii_digit());
        Some(match self.source.as_deref() {
            Some("ts") | Some("typescript") if numeric => format!("ts{code}"),
            _ => code.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_diagnostic_reads_with_or_without_its_optional_parts() {
        let full = Diagnostic::from_value(&json!({
            "range": {"start": {"line": 38, "character": 21}, "end": {"line": 38, "character": 40}},
            "severity": 1, "code": 2322, "source": "ts",
            "message": "Type 'string' is not assignable to type 'boolean'."
        }))
        .unwrap();
        assert_eq!(full.severity, Severity::Error);
        assert_eq!(full.code_label().as_deref(), Some("ts2322"));
        assert_eq!(full.range.start.line, 38);
        let bare = Diagnostic::from_value(&json!({
            "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}},
            "severity": 2, "code": "E0308", "message": "x"
        }))
        .unwrap();
        assert_eq!(bare.severity, Severity::Warning);
        assert_eq!(bare.code_label().as_deref(), Some("E0308"));
        assert!(Diagnostic::from_value(&json!({"message": "no range"})).is_none());
    }
}
