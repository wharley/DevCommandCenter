//! The person's vocabulary (after T3 Code's custom words): terms spelled the
//! way they want, each with up to 8 spellings the model tends to hear
//! instead. The terms steer the models that take a vocabulary; the text is
//! then corrected for every model: a known spelling becomes its term, and a
//! close-enough word (edit distance, Soundex) becomes the term it resembles.

use serde::{Deserialize, Serialize};

pub const MAX_TERMS: usize = 100;
pub const MAX_ALIASES: usize = 8;
pub const MAX_LENGTH: usize = 50;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Term {
    pub term: String,
    #[serde(default)]
    pub aliases: Vec<String>,
}

/// Collapses spaces, drops empty, long and repeated spellings (a spelling
/// counts once across terms and aliases) and keeps the caps.
pub fn normalize(terms: &[Term]) -> Vec<Term> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for entry in terms {
        let term = tidy(&entry.term);
        if term.is_empty() || term.chars().count() > MAX_LENGTH || !seen.insert(term.to_lowercase())
        {
            continue;
        }
        let aliases = entry
            .aliases
            .iter()
            .map(|alias| tidy(alias))
            .filter(|alias| {
                !alias.is_empty()
                    && alias.chars().count() <= MAX_LENGTH
                    && seen.insert(alias.to_lowercase())
            })
            .take(MAX_ALIASES)
            .collect();
        out.push(Term { term, aliases });
        if out.len() == MAX_TERMS {
            break;
        }
    }
    out
}

fn tidy(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Splits "Wharley, DCC" (what the person types) into terms.
pub fn parse_terms(input: &str) -> Vec<String> {
    input
        .split([',', '\n'])
        .map(tidy)
        .filter(|term| !term.is_empty())
        .collect()
}

/// The terms the model is given (in order: the first ones matter most).
pub fn recognition_words(terms: &[Term]) -> Vec<String> {
    terms.iter().map(|entry| entry.term.clone()).collect()
}

/// Rewrites known spellings and close-enough words to their terms.
pub fn correct(text: &str, terms: &[Term]) -> String {
    if terms.is_empty() || text.is_empty() {
        return text.to_string();
    }
    let mut spellings: Vec<(String, &str)> = terms
        .iter()
        .flat_map(|entry| {
            std::iter::once(&entry.term)
                .chain(&entry.aliases)
                .map(move |spelling| (spelling.clone(), entry.term.as_str()))
        })
        .collect();
    spellings.sort_by_key(|(spelling, _)| std::cmp::Reverse(spelling.chars().count()));
    let keys: Vec<(String, &str)> = terms
        .iter()
        .map(|entry| (match_key(&entry.term), entry.term.as_str()))
        .filter(|(key, _)| key.len() >= 2)
        .collect();

    let mut out = String::with_capacity(text.len());
    let mut stretch = 0; // the start of text not yet written
    let mut at = 0;
    while at < text.len() {
        let boundary = text[..at].chars().next_back().is_none_or(|c| !is_word(c));
        let exact = boundary
            .then(|| {
                spellings.iter().find_map(|(spelling, term)| {
                    let end = starts_with_ignoring_case(&text[at..], spelling)? + at;
                    let after = text[end..].chars().next();
                    after.is_none_or(|c| !is_word(c)).then_some((end, *term))
                })
            })
            .flatten();
        match exact {
            Some((end, term)) => {
                out.push_str(&fuzzy(&text[stretch..at], &keys));
                out.push_str(term);
                stretch = end;
                at = end;
            }
            None => at += text[at..].chars().next().map_or(1, char::len_utf8),
        }
    }
    out.push_str(&fuzzy(&text[stretch..], &keys));
    out
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The byte length of `prefix` at the start of `text`, ignoring case.
fn starts_with_ignoring_case(text: &str, prefix: &str) -> Option<usize> {
    let mut chars = text.char_indices();
    for wanted in prefix.chars() {
        let (_, got) = chars.next()?;
        if !got.to_lowercase().eq(wanted.to_lowercase()) {
            return None;
        }
    }
    Some(chars.next().map_or(text.len(), |(index, _)| index))
}

/// Below this (edit distance over length, cut by Soundex) a phrase is taken
/// for the term (T3 Code's threshold).
const MATCH_THRESHOLD: f32 = 0.18;
/// The longest phrase (in words) that can stand for one term.
const MAX_WORDS: usize = 4;

fn fuzzy(text: &str, keys: &[(String, &str)]) -> String {
    if keys.is_empty() {
        return text.to_string();
    }
    let tokens = tokens(text);
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    let mut index = 0;
    while index < tokens.len() {
        let mut best: Option<(f32, usize, &str)> = None;
        for count in (1..=MAX_WORDS.min(tokens.len() - index)).rev() {
            let slice = &tokens[index..index + count];
            // Only spaces may join the words of one phrase.
            if slice.windows(2).any(|pair| {
                !text[pair[0].1..pair[1].0]
                    .chars()
                    .all(|c| c == ' ' || c == '\t')
            }) {
                continue;
            }
            let phrase = &text[slice[0].0..slice[count - 1].1];
            if let Some((score, term)) = best_match(phrase, keys) {
                let better = best.is_none_or(|(best_score, best_count, _)| {
                    score < best_score || (score == best_score && count < best_count)
                });
                if better {
                    best = Some((score, count, term));
                }
            }
        }
        // A short word in front ("o", "a") must not ride along: when the
        // phrase without it matches as well, the match starts later.
        if let Some((score, count, _)) = best.filter(|(_, count, _)| *count > 1) {
            let end = tokens[index + count - 1].1;
            let later = best_match(&text[tokens[index + 1].0..end], keys);
            if later.is_some_and(|(later_score, _)| later_score <= score) {
                best = None;
            }
        }
        match best {
            Some((_, count, term)) => {
                let (start, end) = (tokens[index].0, tokens[index + count - 1].1);
                out.push_str(&text[cursor..start]);
                out.push_str(&keep_case(&text[start..end], term));
                cursor = end;
                index += count;
            }
            None => index += 1,
        }
    }
    out.push_str(&text[cursor..]);
    out
}

/// Words: letters and digits, with ' ’ - inside (byte ranges).
fn tokens(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut last_alnum = 0;
    for (index, c) in text.char_indices() {
        if c.is_alphanumeric() {
            start.get_or_insert(index);
            last_alnum = index + c.len_utf8();
        } else if start.is_some() && matches!(c, '\'' | '’' | '-') {
            continue;
        } else if let Some(begin) = start.take() {
            out.push((begin, last_alnum));
        }
    }
    if let Some(begin) = start {
        out.push((begin, last_alnum));
    }
    out
}

fn best_match<'a>(phrase: &str, keys: &[(String, &'a str)]) -> Option<(f32, &'a str)> {
    let candidate = match_key(phrase);
    if candidate.is_empty() || candidate.len() > MAX_LENGTH {
        return None;
    }
    let mut best: Option<(f32, &str)> = None;
    for (key, term) in keys {
        if candidate.len().min(key.len()) < 4 && &candidate != key {
            continue;
        }
        let longest = candidate.len().max(key.len());
        let gap = candidate.len().abs_diff(key.len()) as f32;
        if gap > (longest as f32 * 0.25).max(2.0) {
            continue;
        }
        let distance = edit_distance(&candidate, key) as f32 / longest as f32;
        let score = if soundex(&candidate) == soundex(key) {
            distance * 0.3
        } else {
            distance
        };
        if score < MATCH_THRESHOLD && best.is_none_or(|(best_score, _)| score < best_score) {
            best = Some((score, term));
        }
    }
    best
}

/// Letters and digits only, lowercase, accents folded (Portuguese speech).
fn match_key(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .map(fold_accent)
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

fn fold_accent(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        other => other,
    }
}

fn soundex(value: &str) -> Option<String> {
    if !value.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let code = |c: char| match c {
        'b' | 'f' | 'p' | 'v' => '1',
        'c' | 'g' | 'j' | 'k' | 'q' | 's' | 'x' | 'z' => '2',
        'd' | 't' => '3',
        'l' => '4',
        'm' | 'n' => '5',
        'r' => '6',
        _ => '0',
    };
    let mut chars = value.chars();
    let first = chars.next()?;
    let mut result = first.to_ascii_uppercase().to_string();
    let mut previous = code(first);
    for c in chars {
        let next = code(c);
        if next != '0' && next != previous {
            result.push(next);
        }
        previous = next;
    }
    result.push_str("000");
    result.truncate(4);
    Some(result)
}

fn edit_distance(left: &str, right: &str) -> usize {
    let right: Vec<char> = right.chars().collect();
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    for (i, l) in left.chars().enumerate() {
        let mut current = vec![i + 1];
        for (j, r) in right.iter().enumerate() {
            let cost = usize::from(l != *r);
            current.push(
                (current[j] + 1)
                    .min(previous[j + 1] + 1)
                    .min(previous[j] + cost),
            );
        }
        previous = current;
    }
    previous[right.len()]
}

/// ALL CAPS stays caps; a capitalised word capitalises a lowercase term; a
/// term with its own capitals (iOS, DCC) keeps them.
fn keep_case(original: &str, term: &str) -> String {
    let letters: Vec<char> = original.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.len() > 1 && letters.iter().all(|c| c.is_uppercase()) {
        return term.to_uppercase();
    }
    let first_upper = letters.first().is_some_and(|c| c.is_uppercase());
    if first_upper && term == term.to_lowercase() {
        let mut chars = term.chars();
        return chars
            .next()
            .map(|c| c.to_uppercase().chain(chars).collect())
            .unwrap_or_default();
    }
    term.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn term(term: &str, aliases: &[&str]) -> Term {
        Term {
            term: term.into(),
            aliases: aliases.iter().map(|alias| alias.to_string()).collect(),
        }
    }

    #[test]
    fn a_known_spelling_becomes_its_term() {
        let terms = [term("Wharley", &["Arley", "Uarley"])];
        assert_eq!(
            correct("Alô, Arley Ornelas da Rocha", &terms),
            "Alô, Wharley Ornelas da Rocha"
        );
        // Not inside another word.
        assert_eq!(correct("Farleyzinho", &terms), "Farleyzinho");
    }

    #[test]
    fn a_close_word_becomes_the_term_and_keeps_its_caps() {
        let terms = [term("Wharley", &[]), term("transcribe.cpp", &[])];
        assert_eq!(correct("oi wharly", &terms), "oi Wharley");
        assert_eq!(
            correct("usa o transcribe cpp", &terms),
            "usa o transcribe.cpp"
        );
        // Far words and short words are left alone.
        assert_eq!(correct("olá mundo", &terms), "olá mundo");
    }

    #[test]
    fn accents_do_not_hide_a_match() {
        let terms = [term("Capivara", &[])];
        assert_eq!(correct("a capivára chegou", &terms), "a Capivara chegou");
    }

    #[test]
    fn spellings_are_tidied_once_each() {
        let terms = normalize(&[
            term("  Dev  Command Center ", &["dev comand center"]),
            term("dev command center", &[]),
            term("", &["x"]),
        ]);
        assert_eq!(
            terms,
            vec![term("Dev Command Center", &["dev comand center"])]
        );
        assert_eq!(
            parse_terms("Wharley, DCC,\n, Zedy"),
            ["Wharley", "DCC", "Zedy"]
        );
    }
}
