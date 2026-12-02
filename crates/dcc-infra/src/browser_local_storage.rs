//! A site's localStorage from a Chromium profile, for the Browser's session
//! import: many web apps keep their login token there, not in a cookie.
//! Chromium keeps every origin's localStorage in one LevelDB under the
//! profile (`Local Storage/leveldb`), unencrypted, each entry keyed
//! `_<origin>\0<key>`, with key and value led by a format byte (0 UTF-16LE,
//! 1 Latin-1). The browser may be running and holds the database's lock, so
//! it is read from a private copy (its immutable tables hard-linked) that
//! is removed afterwards. Values never reach a log or a serialized answer.

use std::fs;
use std::path::Path;

use rusty_leveldb::{LdbIterator, Options, DB};

const MAX_ITEMS: usize = 200;
const MAX_KEY_BYTES: usize = 1024;
const MAX_VALUE_BYTES: usize = 512 * 1024;
/// WebKit's own quota for one origin.
const MAX_TOTAL_BYTES: usize = 5 * 1024 * 1024;

/// Secret-bearing: never logged, serialized or sent over IPC.
pub struct LocalStorageItem {
    pub key: String,
    pub value: String,
}

/// What was found for the origin, and how many were left out (beyond the
/// limits, or in a format that is not text).
#[derive(Default)]
pub struct OriginStorage {
    pub items: Vec<LocalStorageItem>,
    pub skipped: usize,
}

/// The profile's localStorage folder.
pub fn leveldb_dir(profile: &Path) -> std::path::PathBuf {
    profile.join("Local Storage/leveldb")
}

/// `origin`'s items (`https://host[:port]`, as `Url::origin` serializes it).
/// A profile without localStorage has none.
pub fn read_origin(leveldb: &Path, origin: &str) -> Result<OriginStorage, String> {
    if !leveldb.join("CURRENT").is_file() {
        return Ok(OriginStorage::default());
    }
    let copy = tempfile::Builder::new()
        .prefix("dcc-local-storage-")
        .tempdir()
        .map_err(|_| "A private copy of the browser's site data could not be made.".to_string())?;
    private_copy(leveldb, copy.path())
        .map_err(|_| "The browser's site data could not be copied.".to_string())?;
    let options = Options {
        create_if_missing: false,
        ..Options::default()
    };
    let mut db = DB::open(copy.path(), options)
        .map_err(|_| "The browser's site data could not be opened.".to_string())?;
    let mut iter = db
        .new_iter()
        .map_err(|_| "The browser's site data could not be read.".to_string())?;
    let mut found = OriginStorage::default();
    let mut total = 0;
    for prefix in prefixes(origin) {
        iter.seek(&prefix);
        while let Some((key, value)) = iter.current() {
            let Some(name) = key.strip_prefix(prefix.as_slice()) else {
                break;
            };
            match (decode(name), decode(&value)) {
                (Some(key), Some(value))
                    if found.items.len() < MAX_ITEMS
                        && !key.is_empty()
                        && key.len() <= MAX_KEY_BYTES
                        && value.len() <= MAX_VALUE_BYTES
                        && total + key.len() + value.len() <= MAX_TOTAL_BYTES =>
                {
                    total += key.len() + value.len();
                    found.items.push(LocalStorageItem { key, value });
                }
                _ => found.skipped += 1,
            }
            if !iter.advance() {
                break;
            }
        }
    }
    Ok(found)
}

/// Chromium writes the origin without a trailing slash; the spelling with
/// one is read too. A partitioned (third-party) entry has `^` after the
/// origin, never the `\0` both prefixes end with.
fn prefixes(origin: &str) -> [Vec<u8>; 2] {
    let make = |origin: &str| [b"_", origin.as_bytes(), b"\0"].concat();
    let bare = origin.trim_end_matches('/');
    [make(bare), make(&format!("{bare}/"))]
}

/// A key or value as Chromium stores it: the format byte, then the text.
fn decode(raw: &[u8]) -> Option<String> {
    let (format, text) = raw.split_first()?;
    match format {
        0 => {
            if text.len() % 2 != 0 {
                return None;
            }
            let units: Vec<u16> = text
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect();
            String::from_utf16(&units).ok()
        }
        1 => Some(text.iter().map(|&byte| byte as char).collect()),
        _ => None,
    }
}

/// The database's files into `to`: the tables (never rewritten once
/// written) hard-linked when the volume allows, the rest copied; the
/// browser's lock left behind.
fn private_copy(from: &Path, to: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let name = entry.file_name();
        if name == "LOCK" {
            continue;
        }
        let target = to.join(&name);
        let table = Path::new(&name)
            .extension()
            .is_some_and(|extension| extension == "ldb" || extension == "sst");
        if !(table && fs::hard_link(entry.path(), &target).is_ok()) {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn latin1(text: &str) -> Vec<u8> {
        [&[1u8][..], text.as_bytes()].concat()
    }

    fn utf16(text: &str) -> Vec<u8> {
        let mut bytes = vec![0u8];
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        bytes
    }

    fn entry(origin: &str, key: &[u8]) -> Vec<u8> {
        [b"_", origin.as_bytes(), b"\0", key].concat()
    }

    /// A Chromium-shaped database, written and closed (as a browser would
    /// leave it, its lock included).
    fn fixture(dir: &Path, entries: &[(Vec<u8>, Vec<u8>)]) {
        let options = Options {
            create_if_missing: true,
            ..Options::default()
        };
        let mut db = DB::open(dir, options).unwrap();
        db.put(b"VERSION", b"1").unwrap();
        for (key, value) in entries {
            db.put(key, value).unwrap();
        }
        db.flush().unwrap();
    }

    #[test]
    fn reads_only_the_origins_own_entries_in_both_formats() {
        let dir = tempfile::tempdir().unwrap();
        let site = "https://crm.example.test";
        fixture(
            dir.path(),
            &[
                (entry(site, &latin1("accessToken")), latin1("fixture-token")),
                (entry(site, &utf16("nome")), utf16("Ação")),
                (entry("https://crm.example.test.evil.test", &latin1("x")), latin1("no")),
                (entry("https://other.test", &latin1("accessToken")), latin1("no")),
                (
                    [b"_", site.as_bytes(), b"^0https://embedder.test\0", &latin1("x")].concat(),
                    latin1("partitioned"),
                ),
                ([b"META:", site.as_bytes()].concat(), b"meta".to_vec()),
            ],
        );
        let found = read_origin(dir.path(), site).unwrap();
        let mut pairs: Vec<_> = found
            .items
            .iter()
            .map(|item| (item.key.as_str(), item.value.as_str()))
            .collect();
        pairs.sort();
        assert_eq!(pairs, [("accessToken", "fixture-token"), ("nome", "Ação")]);
        assert_eq!(found.skipped, 0);
        // The browser's own database is left as it was.
        assert!(dir.path().join("CURRENT").is_file());
    }

    #[test]
    fn values_beyond_the_limits_or_not_text_are_counted_as_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let site = "http://localhost:4200";
        fixture(
            dir.path(),
            &[
                (entry(site, &latin1("ok")), latin1("1")),
                (entry(site, &latin1("big")), latin1(&"x".repeat(MAX_VALUE_BYTES + 1))),
                (entry(site, &latin1("odd")), vec![0, 0x41]),
                (entry(site, &latin1("unknown")), vec![7, 0x41]),
            ],
        );
        let found = read_origin(dir.path(), site).unwrap();
        assert_eq!(found.items.len(), 1);
        assert_eq!(found.items[0].key, "ok");
        assert_eq!(found.skipped, 3);
    }

    #[test]
    fn a_profile_without_local_storage_has_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let found = read_origin(&dir.path().join("missing"), "https://a.test").unwrap();
        assert!(found.items.is_empty());
    }

    #[test]
    fn both_spellings_of_the_origin_are_read() {
        let [bare, slashed] = prefixes("https://a.test/");
        assert_eq!(bare, b"_https://a.test\0");
        assert_eq!(slashed, b"_https://a.test/\0");
    }
}
