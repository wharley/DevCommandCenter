//! The pictures in an agent's answer, taken out of its words so the room
//! draws them as thumbnails under the bubble (Synara's `replyImages`):
//! markdown images (`![Depois](/tmp/shot.png)`, a file or an `https`
//! address) and plain links to an image file on this computer
//! (`[Antes](/tmp/before.png)`). The rest stays as written: code, tables,
//! an image inside a link, and a remote address written as a link, so an
//! answer never makes the app fetch what it would not have loaded. The
//! "·" or "," that only stood between pictures goes with them, and so does
//! a line left with nothing but its list marker. Each picture shows once,
//! under the first name it was given.

use crate::data::prompt::is_image_path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyImage {
    /// A path on this computer, or an `https` address.
    pub src: String,
    /// The words it was given (alt or link text), or the file's name.
    pub label: String,
    /// Written as `![..](..)` or `[..](..)`: what goes back if it fails.
    pub written: String,
}

impl ReplyImage {
    pub fn remote(&self) -> bool {
        self.src.starts_with("https://")
    }
}

/// A picture on one line: its bytes there and what it is.
struct Found {
    start: usize,
    end: usize,
    image: ReplyImage,
}

/// The `]` closing a `[` at `open`, skipping escapes and code spans.
fn label_end(line: &str, open: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut depth = 0usize;
    let mut index = open;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => index += 1,
            b'`' => index = open_code_end(line, index)?,
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
        index += 1;
    }
    None
}

/// The closing backtick of a code span opening at `at`.
fn open_code_end(line: &str, at: usize) -> Option<usize> {
    line[at + 1..].find('`').map(|offset| at + 1 + offset)
}

/// `(dest "title")` opening at `open`: the address and the byte after `)`.
fn destination(line: &str, open: usize) -> Option<(String, usize)> {
    let rest = &line[open + 1..];
    let trimmed = rest.trim_start_matches(' ');
    let mut index = open + 1 + (rest.len() - trimmed.len());
    let dest = if let Some(inner) = trimmed.strip_prefix('<') {
        let close = inner.find('>')?;
        index += close + 2;
        inner[..close].to_string()
    } else {
        let mut depth = 0usize;
        let begin = index;
        for c in trimmed.chars() {
            match c {
                '(' => depth += 1,
                ')' if depth == 0 => break,
                ')' => depth -= 1,
                c if c.is_whitespace() => break,
                _ => {}
            }
            index += c.len_utf8();
        }
        line[begin..index].to_string()
    };
    let after = &line[index..];
    let after_trim = after.trim_start_matches(' ');
    index += after.len() - after_trim.len();
    if let Some(quote) = after_trim
        .chars()
        .next()
        .filter(|c| *c == '"' || *c == '\'')
    {
        let close = after_trim[1..].find(quote)?;
        index += close + 2;
        let tail = &line[index..];
        index += tail.len() - tail.trim_start_matches(' ').len();
    }
    (line[index..].starts_with(')') && !dest.is_empty()).then(|| (dest, index + 1))
}

/// A link's text without its markdown.
fn plain(label: &str) -> String {
    let mut out = String::new();
    let mut escaped = false;
    for c in label.chars() {
        if escaped {
            out.push(c);
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if !matches!(c, '*' | '_' | '`' | '~') {
            out.push(c);
        }
    }
    out.trim().to_string()
}

/// `%20` and the like, as a link writes a path with spaces.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && let Some(value) = text
                .get(index + 1..index + 3)
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
        {
            out.push(value);
            index += 3;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_string())
}

/// A destination as a file on this computer: absolute, `file://` or `~/`.
fn local_path(dest: &str) -> Option<String> {
    let path = if let Some(rest) = dest.strip_prefix("file://") {
        percent_decode(rest)
    } else if let Some(rest) = dest.strip_prefix("~/") {
        let home = std::env::var("HOME").ok()?;
        format!("{home}/{}", percent_decode(rest))
    } else if dest.starts_with('/') && !dest.starts_with("//") {
        percent_decode(dest)
    } else {
        return None;
    };
    // `/tmp/a.png:12` or `#L3` is a place in a file, not a picture to show.
    is_image_path(&path).then_some(path)
}

fn file_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

/// The pictures written on one line, outside its code spans, in order.
fn pictures(line: &str) -> Vec<Found> {
    let mut found = Vec::new();
    let bytes = line.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => index += 2,
            b'`' => match open_code_end(line, index) {
                Some(close) => index = close + 1,
                None => return found,
            },
            b'[' => {
                let image = index > 0 && bytes[index - 1] == b'!';
                let start = if image { index - 1 } else { index };
                // An image inside a link stays as written.
                let linked = image && start > 0 && bytes[start - 1] == b'[';
                let Some(close) = label_end(line, index) else {
                    index += 1;
                    continue;
                };
                let Some((dest, end)) = line
                    .get(close + 1..)
                    .filter(|rest| rest.starts_with('('))
                    .and_then(|_| destination(line, close + 1))
                else {
                    index = close + 1;
                    continue;
                };
                let src = match local_path(&dest) {
                    Some(path) => Some(path),
                    // A remote picture only when written as one.
                    None if image && dest.starts_with("https://") => Some(dest.clone()),
                    None => None,
                };
                if let Some(src) = src.filter(|_| !linked) {
                    let label = plain(&line[index + 1..close]);
                    found.push(Found {
                        start,
                        end,
                        image: ReplyImage {
                            label: if label.is_empty() {
                                file_name(&src)
                            } else {
                                label
                            },
                            src,
                            written: line[start..end].to_string(),
                        },
                    });
                }
                index = end;
            }
            _ => index += 1,
        }
    }
    found
}

/// Marks that only separate pictures ("Antes · Depois", "a, b").
fn only_separators(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_whitespace() || matches!(c, '·' | '•' | '|' | ',' | '/' | '–' | '—'))
}

/// A line left with nothing but its list or quote marker.
fn empty_line(line: &str) -> bool {
    let rest = line.trim_start().trim_start_matches(['>', ' ']);
    let rest = rest
        .strip_prefix(['-', '*', '+'])
        .or_else(|| {
            let digits = rest.chars().take_while(char::is_ascii_digit).count();
            (digits > 0)
                .then(|| rest[digits..].strip_prefix(['.', ')']))
                .flatten()
        })
        .unwrap_or(rest);
    rest.trim().is_empty()
}

/// The line without its pictures, the separators between them gone.
fn without(line: &str, found: &[Found]) -> String {
    let mut pieces: Vec<&str> = Vec::new();
    let mut from = 0;
    for (index, picture) in found.iter().enumerate() {
        let gap = &line[from..picture.start];
        if index > 0 && only_separators(gap) {
            // Between two pictures: nothing of it stays.
        } else if index > 0 {
            pieces.push(gap.trim_start_matches([' ', '·', '•', '|', ',', '–', '—']));
        } else {
            pieces.push(gap.trim_end_matches([' ', '·', '•', '|', ',', '–', '—']));
        }
        from = picture.end;
    }
    let tail = &line[from..];
    pieces.push(tail.trim_start_matches([' ', '·', '•', '|', ',', '–', '—']));
    let mut out = String::new();
    for piece in pieces.into_iter().filter(|piece| !piece.is_empty()) {
        let joins = piece.starts_with(['.', ',', ';', ':', '!', '?', ')']);
        if !out.is_empty() && !out.ends_with(' ') && !joins {
            out.push(' ');
        }
        out.push_str(piece);
    }
    out.trim_end().to_string()
}

/// The answer's words without its pictures, and the pictures in reading
/// order, each once.
pub fn split_reply_images(text: &str) -> (String, Vec<ReplyImage>) {
    let mut images: Vec<ReplyImage> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    let mut fence: Option<String> = None;
    for line in text.split('\n') {
        let trimmed = line.trim_start();
        if let Some(open) = &fence {
            if trimmed.starts_with(open.as_str()) {
                fence = None;
            }
            lines.push(line.to_string());
            continue;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            let mark: String = trimmed
                .chars()
                .take_while(|c| *c == '`' || *c == '~')
                .collect();
            fence = Some(mark);
            lines.push(line.to_string());
            continue;
        }
        let found = if trimmed.starts_with('|') {
            Vec::new()
        } else {
            pictures(line)
        };
        if found.is_empty() {
            lines.push(line.to_string());
            continue;
        }
        let rest = without(line, &found);
        for picture in found {
            if !images.iter().any(|image| image.src == picture.image.src) {
                images.push(picture.image);
            }
        }
        if !empty_line(&rest) {
            lines.push(rest);
        }
    }
    // No more than one blank line where pictures stood.
    let mut words = String::new();
    let mut blanks = 0;
    for line in lines {
        if line.trim().is_empty() {
            blanks += 1;
            if blanks > 1 {
                continue;
            }
        } else {
            blanks = 0;
        }
        words.push_str(&line);
        words.push('\n');
    }
    (words.trim().to_string(), images)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn srcs(images: &[ReplyImage]) -> Vec<&str> {
        images.iter().map(|image| image.src.as_str()).collect()
    }

    #[test]
    fn pictures_leave_the_words_with_the_marks_between_them() {
        let (words, images) = split_reply_images(
            "O rodapé cobria o botão.\n\n[Antes](/tmp/antes-se.png) · ![Depois](</tmp/depois se.png>)\n\nPronto.",
        );
        assert_eq!(words, "O rodapé cobria o botão.\n\nPronto.");
        assert_eq!(srcs(&images), ["/tmp/antes-se.png", "/tmp/depois se.png"]);
        assert_eq!(images[0].label, "Antes");
        assert_eq!(images[1].written, "![Depois](</tmp/depois se.png>)");
    }

    #[test]
    fn a_picture_inside_a_sentence_keeps_the_sentence() {
        let (words, images) =
            split_reply_images("Veja ![tela](file:///tmp/a%20b.png), ficou certo.");
        assert_eq!(words, "Veja ficou certo.");
        assert_eq!(images[0].src, "/tmp/a b.png");
        let (words, _) = split_reply_images("- ![x](/tmp/x.png)\n- segue");
        assert_eq!(words, "- segue");
    }

    #[test]
    fn code_tables_remote_links_and_linked_images_stay() {
        let kept = [
            "```md\n![a](/tmp/a.png)\n```",
            "`![a](/tmp/a.png)`",
            "| a | ![b](/tmp/b.png) |",
            "[print](https://x.dev/shot.png)",
            "[![badge](https://x.dev/b.svg)](https://x.dev)",
            "[relatório](/tmp/relatorio.pdf)",
            "[código](src/app.rs:12)",
            "![relativa](docs/a.png)",
        ];
        for text in kept {
            assert_eq!(
                split_reply_images(text),
                (text.to_string(), Vec::new()),
                "{text}"
            );
        }
    }

    #[test]
    fn a_remote_picture_written_as_one_shows_and_each_shows_once() {
        let (words, images) = split_reply_images(
            "![Pro](https://x.dev/pro.png)\n\n![](/tmp/a.png) e de novo [a](/tmp/a.png)",
        );
        assert_eq!(words, "e de novo");
        assert_eq!(srcs(&images), ["https://x.dev/pro.png", "/tmp/a.png"]);
        assert!(images[0].remote());
        assert_eq!(images[1].label, "a.png");
    }
}
