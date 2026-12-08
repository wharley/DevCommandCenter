//! Where things are, in the server's terms: file URIs, and columns counted
//! in UTF-16 units (the default) or UTF-8 bytes (when the server agrees).

use std::path::{Path, PathBuf};

/// How the server counts a column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Encoding {
    #[default]
    Utf16,
    Utf8,
}

impl Encoding {
    pub fn from_name(name: Option<&str>) -> Self {
        match name {
            Some("utf-8") => Self::Utf8,
            _ => Self::Utf16,
        }
    }
}

/// The byte in `line` a server column points at (past the end: the end).
pub fn byte_of(line: &str, column: u32, encoding: Encoding) -> usize {
    let column = column as usize;
    match encoding {
        Encoding::Utf8 => {
            let mut at = column.min(line.len());
            while !line.is_char_boundary(at) {
                at -= 1;
            }
            at
        }
        Encoding::Utf16 => {
            let mut units = 0;
            for (byte, ch) in line.char_indices() {
                if units >= column {
                    return byte;
                }
                units += ch.len_utf16();
            }
            line.len()
        }
    }
}

/// The server column of byte `byte` in `line`.
pub fn column_of(line: &str, byte: usize, encoding: Encoding) -> u32 {
    let byte = byte.min(line.len());
    match encoding {
        Encoding::Utf8 => byte as u32,
        Encoding::Utf16 => line[..byte].chars().map(char::len_utf16).sum::<usize>() as u32,
    }
}

fn keeps(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/')
}

/// `file:///…` for an absolute path, with what URIs cannot hold escaped.
pub fn path_to_uri(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut uri = String::from("file://");
    if !text.starts_with('/') {
        uri.push('/');
    }
    for byte in text.bytes() {
        if keeps(byte) || byte == b':' && uri.len() <= 10 {
            uri.push(byte as char);
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

/// The path of a `file:` URI.
pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' && at + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(&rest[at + 1..at + 3], 16) {
                out.push(byte);
                at += 3;
                continue;
            }
        }
        out.push(bytes[at]);
        at += 1;
    }
    let mut text = String::from_utf8(out).ok()?;
    // `file:///C:/x` on Windows.
    if text.len() > 2 && text.as_bytes()[2] == b':' {
        text.remove(0);
    }
    Some(PathBuf::from(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_count_utf16_units_or_bytes() {
        let line = "let é = \"😀x\";";
        // `x` is past the emoji: 2 UTF-16 units, 4 bytes.
        let x = line.find('x').unwrap();
        let utf16 = column_of(line, x, Encoding::Utf16);
        assert_eq!(utf16, 11);
        assert_eq!(byte_of(line, utf16, Encoding::Utf16), x);
        assert_eq!(column_of(line, x, Encoding::Utf8), x as u32);
        assert_eq!(byte_of(line, x as u32, Encoding::Utf8), x);
        assert_eq!(byte_of(line, 999, Encoding::Utf16), line.len());
        // Inside `é` lands on its start.
        assert_eq!(byte_of(line, 5, Encoding::Utf8), 4);
    }

    #[test]
    fn a_path_with_spaces_and_accents_survives_the_uri() {
        let path = Path::new("/Users/ana/meus projetos/ação/src/main.rs");
        let uri = path_to_uri(path);
        assert_eq!(
            uri,
            "file:///Users/ana/meus%20projetos/a%C3%A7%C3%A3o/src/main.rs"
        );
        assert_eq!(uri_to_path(&uri).unwrap(), path);
        assert!(uri_to_path("https://x").is_none());
    }
}
