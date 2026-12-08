//! Which of the server's items fit what is typed, best first: the word's
//! start as typed, then ignoring case, then its letters in order from a
//! part's start (`cS` finds `cancelSubscription`); ties keep the server's
//! order. No GPUI here.

use dcc_infra::lsp::CompletionItem;

/// One item the menu shows: which of the list, and the label's bytes the
/// typed letters matched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    pub index: usize,
    pub matched: Vec<usize>,
}

/// Letters, digits, `_` and `$`: what a name is made of.
pub(crate) fn is_name_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || ch == '$'
}

/// Where the name that ends at `caret` starts.
pub(crate) fn name_start(text: &str, caret: usize) -> usize {
    text[..caret]
        .char_indices()
        .rev()
        .take_while(|(_, ch)| is_name_char(*ch))
        .last()
        .map_or(caret, |(at, _)| at)
}

/// A part of a name starts here: its first letter, after `_`/`$`, or an
/// upper case letter after a lower case one.
fn part_starts(name: &[(usize, char)], at: usize) -> bool {
    at == 0 || {
        let (prev, ch) = (name[at - 1].1, name[at].1);
        !is_name_char(prev)
            || prev == '_'
            || prev == '$'
            || (prev.is_lowercase() && ch.is_uppercase())
    }
}

/// The typed letters in order inside `name`, the first at a part's start,
/// and how many landed on a part's start.
fn letters_in(name: &str, typed: &str) -> Option<(Vec<usize>, usize)> {
    let chars: Vec<(usize, char)> = name.char_indices().collect();
    let wanted: Vec<char> = typed.chars().flat_map(char::to_lowercase).collect();
    let first = wanted.first()?;
    'starts: for begin in 0..chars.len() {
        if !part_starts(&chars, begin) || chars[begin].1.to_lowercase().next() != Some(*first) {
            continue;
        }
        let mut matched = vec![chars[begin].0];
        let mut parts = 1;
        let mut at = begin + 1;
        for want in &wanted[1..] {
            match (at..chars.len()).find(|&j| chars[j].1.to_lowercase().next() == Some(*want)) {
                Some(j) => {
                    matched.push(chars[j].0);
                    parts += usize::from(part_starts(&chars, j));
                    at = j + 1;
                }
                None => continue 'starts,
            }
        }
        return Some((matched, parts));
    }
    None
}

/// The items that fit `typed`, best first.
pub(crate) fn rank(items: &[CompletionItem], typed: &str) -> Vec<Shown> {
    let lower = typed.to_lowercase();
    // (how close, letters off a part's start, the item)
    let mut found: Vec<(u8, usize, Shown)> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            if typed.is_empty() {
                return Some((
                    0,
                    0,
                    Shown {
                        index,
                        matched: Vec::new(),
                    },
                ));
            }
            // A member's filter may start with the `.` it replaces.
            let filter = item.filter.trim_start_matches(|ch| !is_name_char(ch));
            let (bucket, matched, off) = if filter.starts_with(typed) {
                (0, None, 0)
            } else if filter.to_lowercase().starts_with(&lower) {
                (1, None, 0)
            } else {
                let (matched, parts) = letters_in(filter, typed)?;
                let off = matched.len() - parts;
                (2, Some(matched), off)
            };
            // The label shows what matched when it is what was matched.
            let matched = if filter != item.label {
                Vec::new()
            } else {
                matched.unwrap_or_else(|| {
                    item.label
                        .char_indices()
                        .take(typed.chars().count())
                        .map(|(at, _)| at)
                        .collect()
                })
            };
            Some((bucket, off, Shown { index, matched }))
        })
        .collect();
    found.sort_by(|(a_bucket, a_off, a), (b_bucket, b_off, b)| {
        let (a_item, b_item) = (&items[a.index], &items[b.index]);
        (a_bucket, a_off)
            .cmp(&(b_bucket, b_off))
            .then_with(|| a_item.sort.cmp(&b_item.sort))
            .then_with(|| a_item.label.len().cmp(&b_item.label.len()))
            .then_with(|| a_item.label.cmp(&b_item.label))
    });
    found.into_iter().map(|(_, _, shown)| shown).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_infra::lsp::parse_completions;
    use serde_json::json;

    fn items(labels: &[(&str, &str)]) -> Vec<CompletionItem> {
        let list: Vec<_> = labels
            .iter()
            .map(|(label, sort)| json!({"label": label, "sortText": sort}))
            .collect();
        parse_completions(&json!(list)).items
    }

    fn labels(items: &[CompletionItem], typed: &str) -> Vec<String> {
        rank(items, typed)
            .iter()
            .map(|shown| items[shown.index].label.clone())
            .collect()
    }

    #[test]
    fn the_typed_start_comes_first_then_case_then_parts() {
        let list = items(&[
            ("CanvasKit", "1"),
            ("cancelSubscription", "2"),
            ("canManage", "2"),
            ("isCancelled", "0"),
            ("acme", "0"),
        ]);
        assert_eq!(
            labels(&list, "can"),
            [
                "canManage",
                "cancelSubscription",
                "CanvasKit",
                "isCancelled"
            ]
        );
        // Letters on a part's start beat the server's order.
        assert_eq!(labels(&list, "cS"), ["cancelSubscription", "CanvasKit"]);
        // Without a typed letter the server's order stands.
        assert_eq!(labels(&list, "")[..2], ["acme", "isCancelled"]);
    }

    #[test]
    fn a_member_filter_with_its_dot_still_matches_by_prefix() {
        let list = parse_completions(&json!([
            {"label": "toString", "filterText": ".toString", "sortText": "11"},
            {"label": "slice", "filterText": ".slice", "sortText": "11"}
        ]))
        .items;
        assert_eq!(labels(&list, "s"), ["slice", "toString"]);
        assert_eq!(rank(&list, "sl")[0].matched, vec![0, 1]);
    }

    #[test]
    fn the_matched_letters_are_marked_on_the_label() {
        let list = items(&[("cancelSubscription", "1")]);
        assert_eq!(rank(&list, "cS")[0].matched, vec![0, 6]);
        assert_eq!(rank(&list, "can")[0].matched, vec![0, 1, 2]);
    }

    #[test]
    fn a_name_starts_after_what_is_not_part_of_it() {
        assert_eq!(name_start("res.data.can", 12), 9);
        assert_eq!(name_start("res.", 4), 4);
        assert_eq!(name_start("a $store", 8), 2);
    }
}
