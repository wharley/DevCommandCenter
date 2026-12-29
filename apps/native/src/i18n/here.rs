//! `say("machines.common.retry")`: the catalogs without an `App` at hand,
//! for the texts that plain functions of the data and the screens build.
//! The window's thread speaks the locale `I18n::init` gave it; any other
//! thread follows the last one given.

use std::cell::RefCell;
use std::fmt::Display;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;

use super::{Args, I18n, Locale};

static ENGLISH: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct Here {
    given: Option<Locale>,
    texts: Option<I18n>,
}

thread_local! {
    static HERE: RefCell<Here> = RefCell::default();
}

pub(super) fn give(locale: Locale) {
    ENGLISH.store(locale == Locale::En, Ordering::Relaxed);
    HERE.with_borrow_mut(|here| here.given = Some(locale));
}

fn with<T>(read: impl FnOnce(&I18n) -> T) -> T {
    HERE.with_borrow_mut(|here| {
        let locale = here.given.unwrap_or(if ENGLISH.load(Ordering::Relaxed) {
            Locale::En
        } else {
            Locale::PtBr
        });
        if here.texts.as_ref().map(I18n::locale) != Some(locale) {
            here.texts = None;
        }
        read(here.texts.get_or_insert_with(|| I18n::new(locale)))
    })
}

pub fn say(key: &str) -> String {
    with(|texts| texts.t(key).to_string())
}

pub fn say_with(key: &str, values: &[(&'static str, &dyn Display)]) -> String {
    let args = values.iter().fold(Args::default(), |args, (name, value)| {
        args.with(name, value.to_string())
    });
    with(|texts| texts.t_with(key, &args).to_string())
}

pub fn spoken() -> Locale {
    with(I18n::locale)
}

/// The Portuguese catalog beside the spoken one, for `heard`.
pub(super) fn with_portuguese<T>(read: impl FnOnce(&Value, &I18n) -> T) -> T {
    static PORTUGUESE: LazyLock<Value> =
        LazyLock::new(|| serde_json::from_str(super::PT_BR).unwrap_or(Value::Null));
    with(|texts| read(&PORTUGUESE, texts))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use super::*;

    fn fields(text: &str) -> BTreeSet<&str> {
        text.split("{{")
            .skip(1)
            .filter_map(|part| part.split_once("}}").map(|(name, _)| name))
            .collect()
    }

    fn texts<'a>(value: &'a Value, key: String, out: &mut Vec<(String, &'a str)>) {
        match value {
            Value::Object(items) => items
                .iter()
                .for_each(|(name, value)| texts(value, format!("{key}.{name}"), out)),
            Value::String(text) => out.push((key, text)),
            _ => {}
        }
    }

    #[test]
    fn a_thread_speaks_the_locale_it_was_given() {
        give(Locale::PtBr);
        assert_eq!(say("machines.common.retry"), "Tentar de novo");
        give(Locale::En);
        assert_eq!(say("machines.common.retry"), "Try again");
        assert_eq!(say_with("machines.common.days", &[("days", &3)]), "3 days");
    }

    #[test]
    fn the_machines_texts_match_in_both_languages() {
        let catalog = |source| serde_json::from_str::<Value>(source).unwrap();
        let (portuguese, english) = (catalog(super::super::PT_BR), catalog(super::super::EN));
        let (mut ours, mut theirs) = (Vec::new(), Vec::new());
        texts(&portuguese["machines"], "machines".into(), &mut ours);
        texts(&english["machines"], "machines".into(), &mut theirs);
        assert_eq!(ours.len(), theirs.len());
        for ((key, text), (other, translated)) in ours.iter().zip(&theirs) {
            assert_eq!(key, other);
            assert_eq!(fields(text), fields(translated), "{key}");
        }
    }

    /// A key with a typo would show itself on the screen.
    #[test]
    fn every_machines_key_the_app_names_exists() {
        fn read(folder: &Path, out: &mut String) {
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
        read(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut source,
        );
        let catalog = I18n::new(Locale::En);
        let mut named = 0;
        for part in source.split("\"machines.").skip(1) {
            let key = format!("machines.{}", part.split('"').next().unwrap());
            // Not a key: this test's own text.
            if !key.ends_with(|c: char| c.is_ascii_alphanumeric())
                || key.contains(|c: char| !c.is_ascii_alphanumeric() && c != '.')
            {
                continue;
            }
            // `counted` adds the number to these.
            let known = catalog.has(&key, &Args::default())
                || catalog.has(&format!("{key}One"), &Args::default());
            assert!(known, "{key}");
            named += 1;
        }
        assert!(named > 300);
    }
}
