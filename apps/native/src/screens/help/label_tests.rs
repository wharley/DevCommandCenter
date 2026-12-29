//! Every `[Rótulo]` of the help against the app's own source: the catalogs
//! still carry labels no screen draws, so being in them is not enough. A
//! label counts when the source reads its key, or writes it as it is (the
//! machines' screens do).

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use super::{TOPICS, topics};

const CATALOGS: [(&str, &str); 2] = [
    ("pt-BR", include_str!("../../../locales/pt-BR/common.json")),
    ("en", include_str!("../../../locales/en/common.json")),
];

/// The app's source without its tests, its comments and the onboarding's
/// drawing of the app.
fn source() -> String {
    fn read(folder: &Path, out: &mut String) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            if path.is_dir() {
                if name != "tests" {
                    read(&path, out);
                }
            } else if name.ends_with(".rs") && !name.contains("tests") && name != "mockup.rs" {
                for line in std::fs::read_to_string(&path).unwrap().lines() {
                    if !line.trim_start().starts_with("//") {
                        out.push_str(line);
                        out.push('\n');
                    }
                }
            }
        }
    }
    let mut out = String::new();
    read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut out);
    out
}

/// Each text of the catalog outside the help, with the keys that say it.
fn labels(value: &Value, key: &str, out: &mut BTreeMap<String, Vec<String>>) {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                if key.is_empty() && name == "help" {
                    continue;
                }
                let key = if key.is_empty() {
                    name.clone()
                } else {
                    format!("{key}.{name}")
                };
                labels(value, &key, out);
            }
        }
        Value::String(text) => out.entry(text.clone()).or_default().push(key.to_string()),
        _ => {}
    }
}

/// The key as it is, or built from a prefix (`"automation.{key}"`) whose
/// last part the source also names (`"beforePush"`).
fn reads(source: &str, key: &str) -> bool {
    if source.contains(&format!("\"{key}\"")) {
        return true;
    }
    let parts: Vec<&str> = key.split('.').collect();
    (1..parts.len()).any(|at| {
        source.contains(&format!("\"{}.{{", parts[..at].join(".")))
            && parts[at..].iter().all(|part| {
                source.contains(&format!("\"{part}\"")) || source.contains(&format!(".{part}\""))
            })
    })
}

fn texts<'a>(value: &'a Value, out: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => out.push(text),
        Value::Array(items) => items.iter().for_each(|item| texts(item, out)),
        Value::Object(fields) => fields.values().for_each(|item| texts(item, out)),
        _ => {}
    }
}

#[test]
fn every_label_the_help_names_is_drawn_by_the_app() {
    let source = source();
    let mut missing = Vec::new();
    for (locale, catalog) in CATALOGS {
        let catalog: Value = serde_json::from_str(catalog).unwrap();
        let mut known = BTreeMap::new();
        labels(&catalog, "", &mut known);
        for id in TOPICS {
            let mut copy = Vec::new();
            texts(&catalog["help"]["topics"][id], &mut copy);
            for text in copy {
                let (plain, ranges) = topics::chips(text);
                for range in ranges {
                    let label = &plain[range];
                    let drawn = source.contains(&format!("\"{label}\""))
                        || known
                            .get(label)
                            .is_some_and(|keys| keys.iter().any(|key| reads(&source, key)));
                    if !drawn {
                        missing.push(format!("{locale} {id}: [{label}]"));
                    }
                }
            }
        }
    }
    assert!(
        missing.is_empty(),
        "no screen draws:\n{}",
        missing.join("\n")
    );
}

/// A topic taken off the list leaves no copy behind.
#[test]
fn the_catalogs_hold_only_the_listed_topics() {
    for (locale, catalog) in CATALOGS {
        let catalog: Value = serde_json::from_str(catalog).unwrap();
        for id in catalog["help"]["topics"].as_object().unwrap().keys() {
            assert!(TOPICS.contains(&id.as_str()), "{locale} {id}");
        }
    }
}
