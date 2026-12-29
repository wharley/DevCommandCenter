//! What the desktop and the machines answer comes in Portuguese. `heard`
//! says it in the app's language: a text that reads like one of
//! `machines.heard` in the Portuguese catalog takes the same entry of the
//! other one, with what filled its `{{name}}`s. Anything else stays as it
//! came.

use serde_json::Value;

use super::{Args, Locale, here, interpolate};

/// What fills each `{{name}}` of `template` when `text` reads like it.
fn filled(template: &str, text: &str) -> Option<Vec<(String, String)>> {
    let mut parts = template.split("{{");
    let mut rest = text.strip_prefix(parts.next()?)?;
    let mut found = Vec::new();
    let mut parts = parts.peekable();
    while let Some(part) = parts.next() {
        let (name, after) = part.split_once("}}")?;
        let end = if parts.peek().is_none() {
            rest.strip_suffix(after)?.len()
        } else {
            rest.find(after)?
        };
        found.push((name.to_string(), rest[..end].to_string()));
        rest = &rest[end + after.len()..];
    }
    rest.is_empty().then_some(found)
}

fn entry<'a>(catalog: &'a Value) -> Option<&'a serde_json::Map<String, Value>> {
    catalog.get("machines")?.get("heard")?.as_object()
}

pub fn heard(text: &str) -> String {
    if here::spoken() == Locale::PtBr {
        return text.to_string();
    }
    here::with_portuguese(|said, texts| translated(text, entry(said)?, entry(&texts.catalog)?))
        .unwrap_or_else(|| text.to_string())
}

fn translated(
    text: &str,
    said: &serde_json::Map<String, Value>,
    texts: &serde_json::Map<String, Value>,
) -> Option<String> {
    // The most exact entry: the one with the longest words of its own.
    let (key, found) = said
        .iter()
        .filter_map(|(key, template)| {
            let template = template.as_str()?;
            Some((template.len(), key, filled(template, text)?))
        })
        .max_by_key(|(length, ..)| *length)
        .map(|(_, key, found)| (key, found))?;
    let mut args = Args::default();
    for (name, value) in found {
        let value = translated(&value, said, texts).unwrap_or(value);
        args.values.insert(name.into(), value);
    }
    Some(interpolate(texts.get(key)?.as_str()?, &args))
}

#[cfg(test)]
mod tests {
    use super::super::I18n;
    use super::*;

    fn english(text: &str) -> String {
        here::give(Locale::En);
        heard(text)
    }

    #[test]
    fn an_answer_reads_in_english_with_what_filled_it() {
        assert_eq!(
            english("a máquina não respondeu (nada respondeu em 10.0.0.1:22)"),
            "the machine did not answer (nothing answered at 10.0.0.1:22)"
        );
        assert_eq!(
            english("Ubuntu 26.04 · x86_64 · 16 GB · 178 GB livres · systemd"),
            "Ubuntu 26.04 · x86_64 · 16 GB · 178 GB free · systemd"
        );
        assert_eq!(english("A máquina não tem git."), "The machine has no git.");
    }

    #[test]
    fn an_unknown_answer_and_portuguese_stay_as_they_came() {
        assert_eq!(english("no such machine"), "no such machine");
        here::give(Locale::PtBr);
        assert_eq!(heard("endereço inválido"), "endereço inválido");
    }

    /// The server's words, so an answer it rewords is not left behind.
    #[test]
    fn every_heard_text_is_still_said_by_the_server() {
        fn read(folder: &std::path::Path, out: &mut String) {
            for file in std::fs::read_dir(folder).unwrap() {
                let path = file.unwrap().path();
                if path.is_dir() {
                    read(&path, out);
                } else if path.extension().is_some_and(|kind| kind == "rs") {
                    out.push_str(&std::fs::read_to_string(&path).unwrap());
                }
            }
        }
        let mut source = String::new();
        let server = concat!(env!("CARGO_MANIFEST_DIR"), "/../../crates/dcc-server/src");
        read(std::path::Path::new(server), &mut source);
        // A string split with `\` at the line's end reads as one.
        let mut whole = String::new();
        let mut lines = source.split("\\\n");
        whole.push_str(lines.next().unwrap());
        lines.for_each(|line| whole.push_str(line.trim_start()));
        let texts = I18n::new(Locale::PtBr);
        for (key, template) in entry(&texts.catalog).unwrap() {
            for part in template.as_str().unwrap().split("{{") {
                let own = part.split_once("}}").map_or(part, |(_, after)| after);
                assert!(whole.contains(own), "{key}: {own}");
            }
        }
    }
}
