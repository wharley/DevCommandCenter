//! The reviewer's reading guide for a large pull request (the T3 "review
//! guide"): numbered stops in the order the change reads best, each with
//! its files, a line on what it does, at most one call only the person can
//! make, and a few points anchored on lines the patches show. It comes in
//! the same answer as the verdict; a pull request under
//! `GUIDE_MIN_FILES` gets none and its list stays as the forge gives it.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::code::{draft_key, File};
use super::hub::Detail;

/// Below this many changed files the list is short enough to read as is.
pub const GUIDE_MIN_FILES: usize = 8;
/// Stops kept at most, as the reference does.
const MAX_STOPS: usize = 8;
/// Points kept at most on one stop.
const MAX_POINTS: usize = 3;
/// The kinds of call a stop can ask the person to make.
pub const ATTENTION_KINDS: [&str; 5] = ["tradeoff", "contract", "product", "risk", "accessibility"];

/// What the prompt adds when the pull request is large enough.
pub const GUIDE_RULES: &str = "Also return \"guide\": a reading tour of the change for the person deciding whether it lands. Stops are read in order, each building on the ones before (the contract or data shape first, then what implements it, then its callers and the UI); usually 2 to 6, at most 8. The last stop may group the mechanical rest (renames, snapshots, fixtures, lockfiles, docs) and say what pattern holds there. Each stop:\n- \"title\": what the stop accomplishes, like \"The model picker moves into the tray\". Not a file name.\n- \"summary\": two or three sentences, before vs after and why it matters for the next stops. Never narrate code line by line.\n- \"attention\": null, or {\"kind\":\"tradeoff|contract|product|risk|accessibility\",\"note\":\"...\"} naming the one call only the person can make at this stop. Most stops have null. Not a bug (those are comments), not a missing test, not a naming nit.\n- \"files\": the changed file paths this stop owns, in reading order. Every changed file belongs to exactly one stop.\n- \"points\": at most 3 {\"path\",\"line\",\"side\",\"note\"} on lines the supplied patches show, in this stop's files, explaining what the code alone does not say (why it is shaped this way, what it connects to). A point explains; it is not a finding.\nWrite titles, summaries and notes in the language of the pull request's description.";

/// The shape the prompt asks for, after the comments.
pub const GUIDE_SHAPE: &str = ",\"guide\":[{\"title\":\"...\",\"summary\":\"...\",\"attention\":null,\"files\":[\"exact changed file path\"],\"points\":[{\"path\":\"exact changed file path\",\"line\":123,\"side\":\"right\",\"note\":\"...\"}]}]";

/// A patch's mark: it changes when the file's diff does.
pub fn patch_mark(patch: Option<&str>) -> String {
    let patch = patch.unwrap_or_default();
    // FNV-1a: stable across runs, unlike the standard hasher.
    let hash = patch.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{}:{hash:016x}", patch.len())
}

/// Whether this pull request gets a guide.
pub fn wanted(detail: &Detail) -> bool {
    detail.files.len() >= GUIDE_MIN_FILES
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Attention {
    /// One of `ATTENTION_KINDS`, or empty when the answer named another.
    pub kind: String,
    pub note: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuidePoint {
    pub path: String,
    pub line: u32,
    /// `left` or `right`.
    pub side: String,
    pub note: String,
}

impl GuidePoint {
    pub fn key(&self) -> String {
        draft_key(&self.path, self.line, &self.side)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuideStop {
    pub title: String,
    pub summary: String,
    pub attention: Option<Attention>,
    pub files: Vec<String>,
    pub points: Vec<GuidePoint>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReviewGuide {
    pub stops: Vec<GuideStop>,
    /// Each changed file's patch mark when the guide was written: a file
    /// whose diff changed, left or came since says the guide may no longer
    /// fit.
    pub marks: BTreeMap<String, String>,
}

impl ReviewGuide {
    /// The stop that owns this file.
    pub fn stop_of(&self, path: &str) -> Option<usize> {
        self.stops
            .iter()
            .position(|stop| stop.files.iter().any(|file| file == path))
    }

    /// The changed files no stop owns (left out, or new since), in the
    /// forge's order.
    pub fn rest<'a>(&self, detail: &'a Detail) -> Vec<&'a File> {
        detail
            .files
            .iter()
            .filter(|file| self.stop_of(&file.path).is_none())
            .collect()
    }

    /// The stop's files that are still in the pull request, in its order.
    pub fn files_of<'a>(&self, stop: usize, detail: &'a Detail) -> Vec<&'a File> {
        self.stops.get(stop).map_or_else(Vec::new, |stop| {
            stop.files
                .iter()
                .filter_map(|path| detail.files.iter().find(|file| &file.path == path))
                .collect()
        })
    }

    /// Where a stop opens: its first point's file, else its first file.
    pub fn entry(&self, stop: usize, detail: &Detail) -> Option<String> {
        let files = self.files_of(stop, detail);
        self.stops
            .get(stop)?
            .points
            .iter()
            .map(|point| point.path.as_str())
            .find(|path| files.iter().any(|file| file.path == *path))
            .or_else(|| files.first().map(|file| file.path.as_str()))
            .map(str::to_string)
    }

    /// The pull request moved on since: a file changed or left, or a new
    /// one came.
    pub fn stale(&self, detail: &Detail) -> bool {
        let changed = self.marks.iter().any(|(path, mark)| {
            detail
                .files
                .iter()
                .find(|file| &file.path == path)
                .is_none_or(|file| patch_mark(file.patch.as_deref()) != *mark)
        });
        changed
            || detail
                .files
                .iter()
                .any(|file| !self.marks.contains_key(&file.path))
    }

    /// The point on this line of the diff, if the guide anchored one there.
    pub fn point_at(&self, key: &str) -> Option<&GuidePoint> {
        self.stops
            .iter()
            .flat_map(|stop| stop.points.iter())
            .find(|point| point.key() == key)
    }

    pub fn has_attention(&self) -> bool {
        self.stops.iter().any(|stop| stop.attention.is_some())
    }
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string()
}

/// The answer's `guide`, kept to what the pull request has: files it
/// changed (each in the first stop naming it), points on lines its patches
/// show in that stop's files. `None` for a small pull request, no guide,
/// or nothing left of it.
pub fn parse_guide(
    parsed: &Value,
    detail: &Detail,
    reviewable: &HashSet<String>,
) -> Option<ReviewGuide> {
    if !wanted(detail) {
        return None;
    }
    let changed: HashSet<&str> = detail.files.iter().map(|file| file.path.as_str()).collect();
    let mut placed: HashSet<String> = HashSet::new();
    let mut stops = Vec::new();
    for value in parsed.get("guide")?.as_array()? {
        if stops.len() == MAX_STOPS {
            break;
        }
        let title = text(value, "title");
        if title.is_empty() {
            continue;
        }
        let files: Vec<String> = value
            .get("files")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|path| changed.contains(path))
            .filter(|path| placed.insert(path.to_string()))
            .map(str::to_string)
            .collect();
        if files.is_empty() {
            continue;
        }
        let points = value
            .get("points")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|point| {
                let path = text(point, "path");
                let line = point.get("line").and_then(Value::as_u64)?;
                let line = u32::try_from(line).ok()?;
                let side = if text(point, "side") == "left" {
                    "left"
                } else {
                    "right"
                };
                let note = text(point, "note");
                let key = draft_key(&path, line, side);
                (!note.is_empty() && files.contains(&path) && reviewable.contains(&key)).then(
                    || GuidePoint {
                        path,
                        line,
                        side: side.to_string(),
                        note,
                    },
                )
            })
            .take(MAX_POINTS)
            .collect();
        let attention = value.get("attention").and_then(|attention| {
            let note = text(attention, "note");
            let kind = text(attention, "kind").to_ascii_lowercase();
            (!note.is_empty()).then(|| Attention {
                kind: if ATTENTION_KINDS.contains(&kind.as_str()) {
                    kind
                } else {
                    String::new()
                },
                note,
            })
        });
        stops.push(GuideStop {
            title,
            summary: text(value, "summary"),
            attention,
            files,
            points,
        });
    }
    if stops.is_empty() {
        return None;
    }
    let marks = detail
        .files
        .iter()
        .map(|file| (file.path.clone(), patch_mark(file.patch.as_deref())))
        .collect();
    Some(ReviewGuide { stops, marks })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> File {
        File {
            path: path.into(),
            patch: Some("@@ -1,2 +1,2 @@\n keep\n-old\n+new".into()),
            ..Default::default()
        }
    }

    fn detail(count: usize) -> Detail {
        Detail {
            files: (0..count).map(|n| file(&format!("src/f{n}.rs"))).collect(),
            ..Default::default()
        }
    }

    fn reviewable(detail: &Detail) -> HashSet<String> {
        detail
            .files
            .iter()
            .map(|file| draft_key(&file.path, 2, "right"))
            .collect()
    }

    fn read(json: &str, detail: &Detail) -> Option<ReviewGuide> {
        let value: Value = serde_json::from_str(json).unwrap();
        parse_guide(&value, detail, &reviewable(detail))
    }

    #[test]
    fn a_guide_keeps_only_what_the_pull_request_has() {
        let detail = detail(9);
        let guide = read(
            r#"{"guide":[
                {"title":" The shape first ","summary":"Before vs after.","attention":{"kind":"Contract","note":"Old rows read as empty."},
                 "files":["src/f1.rs","src/nope.rs","src/f0.rs"],
                 "points":[{"path":"src/f1.rs","line":2,"side":"right","note":"Why ?? []"},
                           {"path":"src/f1.rs","line":9,"note":"not shown"},
                           {"path":"src/f5.rs","line":2,"note":"another stop's file"}]},
                {"title":"","files":["src/f2.rs"]},
                {"title":"Again","files":["src/f1.rs"]},
                {"title":"The rest","attention":{"kind":"vibes","note":"Look"},"files":["src/f2.rs","src/f3.rs"]}
            ]}"#,
            &detail,
        )
        .unwrap();
        let titles: Vec<_> = guide.stops.iter().map(|stop| stop.title.as_str()).collect();
        // Untitled and emptied stops are gone; each file sits in one stop.
        assert_eq!(titles, ["The shape first", "The rest"]);
        assert_eq!(guide.stops[0].files, ["src/f1.rs", "src/f0.rs"]);
        let attention = guide.stops[0].attention.as_ref().unwrap();
        assert_eq!(attention.kind, "contract");
        assert_eq!(guide.stops[1].attention.as_ref().unwrap().kind, "");
        assert_eq!(guide.stops[0].points.len(), 1);
        assert!(guide.point_at("src/f1.rs:right:2").is_some());
        assert_eq!(guide.stop_of("src/f3.rs"), Some(1));
        // What no stop placed is the rest; leaving it out is not a change.
        assert_eq!(guide.rest(&detail).len(), 5);
        assert!(!guide.stale(&detail));
    }

    #[test]
    fn a_small_pull_request_or_no_guide_gets_none() {
        let json = r#"{"guide":[{"title":"All","files":["src/f0.rs"]}]}"#;
        assert!(read(json, &detail(GUIDE_MIN_FILES - 1)).is_none());
        assert!(read(r#"{"summary":"ok"}"#, &detail(9)).is_none());
        assert!(read(r#"{"guide":[{"title":"Gone","files":["x"]}]}"#, &detail(9)).is_none());
    }

    #[test]
    fn a_changed_diff_makes_the_guide_stale() {
        let mut detail = detail(8);
        let all: Vec<String> = detail.files.iter().map(|file| file.path.clone()).collect();
        let json = serde_json::json!({"guide":[{"title":"All","files": all}]}).to_string();
        let guide = read(&json, &detail).unwrap();
        assert!(!guide.stale(&detail));
        detail.files[3].patch = Some("@@ -1 +1 @@\n+changed".into());
        assert!(guide.stale(&detail));
        // A file that came after it, too.
        let mut grown = super::tests::detail(8);
        grown.files.push(file("src/new.rs"));
        assert!(guide.stale(&grown));
        // It reads back as it was kept.
        let back: ReviewGuide =
            serde_json::from_slice(&serde_json::to_vec(&guide).unwrap()).unwrap();
        assert_eq!(back, guide);
    }
}
