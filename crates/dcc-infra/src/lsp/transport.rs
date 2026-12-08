//! The language server's wire: each message a JSON body after a
//! `Content-Length` header and a blank line (LSP base protocol).

use std::io::{self, BufRead, Write};

use serde_json::Value;

/// Writes one message with its header.
pub fn write_message(writer: &mut impl Write, message: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    write!(writer, "Content-Length: {}\r\n\r\n", body.len())?;
    writer.write_all(&body)?;
    writer.flush()
}

/// Reads the next message; `None` once the stream ends between messages.
pub fn read_message(reader: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut length: Option<usize> = None;
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return if length.is_none() {
                Ok(None)
            } else {
                Err(io::ErrorKind::UnexpectedEof.into())
            };
        }
        let header = line.trim_end_matches(['\r', '\n']);
        if header.is_empty() {
            if length.is_some() {
                break;
            }
            continue;
        }
        if let Some((name, value)) = header.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().ok();
            }
        }
    }
    let length = length.ok_or_else(|| io::Error::other("message without Content-Length"))?;
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_message_goes_and_comes_back_whole() {
        let mut wire = Vec::new();
        write_message(
            &mut wire,
            &json!({"jsonrpc": "2.0", "id": 1, "method": "ação"}),
        )
        .unwrap();
        write_message(&mut wire, &json!({"jsonrpc": "2.0", "method": "b"})).unwrap();
        assert!(String::from_utf8_lossy(&wire).starts_with("Content-Length: "));
        let mut reader = io::Cursor::new(wire);
        let first = read_message(&mut reader).unwrap().unwrap();
        assert_eq!(first["method"], "ação");
        let second = read_message(&mut reader).unwrap().unwrap();
        assert_eq!(second["method"], "b");
        assert!(read_message(&mut reader).unwrap().is_none());
    }

    #[test]
    fn other_headers_are_skipped_and_a_cut_body_fails() {
        let wire = b"Content-Type: application/vscode-jsonrpc\r\ncontent-length: 2\r\n\r\n{}";
        let mut reader = io::Cursor::new(wire.to_vec());
        assert_eq!(read_message(&mut reader).unwrap().unwrap(), json!({}));
        let mut cut = io::Cursor::new(b"Content-Length: 10\r\n\r\n{}".to_vec());
        assert!(read_message(&mut cut).is_err());
    }
}
