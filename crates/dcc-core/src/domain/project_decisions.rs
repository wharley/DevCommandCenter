//! Team decisions: what a project's team decided and why ("prices are kept
//! in cents, because of rounding at checkout"), one file each in
//! `.devcommandcenter/decisions/<name>.md`, committed with the change that
//! made them. Unlike a note in the memory, which stays on one machine, a
//! decision travels with Git: a colleague who pulls has it, and reviews it in
//! the pull request. Unlike a rule, it is not checked: it is context every
//! session gets, and a newer decision may replace it (`replaces`).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::project_rules::slug;

/// Where decisions live in a checkout, next to the rules.
pub const DECISIONS_DIR: &str = ".devcommandcenter/decisions";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDecision {
    /// The file's stem: a lower-kebab slug.
    pub name: String,
    pub title: String,
    /// When it was decided, `YYYY-MM-DD`; empty when the file has none.
    #[serde(default)]
    pub date: String,
    /// The decision this one replaces, by file name.
    #[serde(default)]
    pub replaces: Option<String>,
    /// The decision and its reason.
    #[serde(default)]
    pub body: String,
}

/// Reads a decision file; a file with no frontmatter is all body, titled by
/// its name.
pub fn parse(name: &str, raw: &str) -> ProjectDecision {
    let raw = raw.trim_start_matches('\u{feff}');
    let (front, body) = raw
        .strip_prefix("---")
        .and_then(|rest| rest.split_once("\n---"))
        .map(|(front, body)| (front, body.trim_start_matches(['\r', '\n'])))
        .unwrap_or(("", raw));
    let value = |key: &str| {
        front.lines().find_map(|line| {
            let (found, value) = line.split_once(':')?;
            (found.trim() == key)
                .then(|| value.trim().to_string())
                .filter(|value| !value.is_empty())
        })
    };
    ProjectDecision {
        name: name.to_string(),
        title: value("title").unwrap_or_else(|| name.to_string()),
        date: value("date").unwrap_or_default(),
        replaces: value("replaces").map(|other| slug(&other)),
        body: body.trim().to_string(),
    }
}

/// The decision's file: frontmatter with only what is set, then the text.
pub fn render(decision: &ProjectDecision) -> String {
    let mut out = format!("---\ntitle: {}\n", one_line(&decision.title));
    if !decision.date.trim().is_empty() {
        out.push_str(&format!("date: {}\n", decision.date.trim()));
    }
    if let Some(replaces) = decision.replaces.as_deref().filter(|r| !r.is_empty()) {
        out.push_str(&format!("replaces: {replaces}\n"));
    }
    out.push_str("---\n\n");
    out.push_str(decision.body.trim());
    out.push('\n');
    out
}

fn one_line(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The decision that replaced `decision`, if one did.
pub fn replaced_by<'a>(
    decision: &ProjectDecision,
    all: &'a [ProjectDecision],
) -> Option<&'a ProjectDecision> {
    all.iter()
        .find(|other| other.replaces.as_deref() == Some(decision.name.as_str()))
}

/// The decisions that still hold, newest first.
pub fn in_force(all: &[ProjectDecision]) -> Vec<&ProjectDecision> {
    let mut current: Vec<&ProjectDecision> = all
        .iter()
        .filter(|decision| replaced_by(decision, all).is_none())
        .collect();
    current.sort_by(|left, right| {
        right
            .date
            .cmp(&left.date)
            .then_with(|| left.name.cmp(&right.name))
    });
    current
}

/// The body's first sentence, for a list.
fn gist(body: &str) -> String {
    let line = one_line(body);
    let end = line
        .char_indices()
        .find(|(index, c)| {
            matches!(c, '.' | '!' | '?')
                && line[index + c.len_utf8()..]
                    .chars()
                    .next()
                    .is_none_or(char::is_whitespace)
        })
        .map(|(index, c)| index + c.len_utf8())
        .unwrap_or(line.len());
    let sentence = &line[..end];
    if sentence.chars().count() > 220 {
        let cut: String = sentence.chars().take(219).collect();
        format!("{}…", cut.trim_end())
    } else {
        sentence.to_string()
    }
}

/// The decisions in force for a session's start, within `max_chars`: each
/// one's title, date and first sentence, and where to read the rest. Empty
/// when there are none.
pub fn index_text(all: &[ProjectDecision], max_chars: usize) -> String {
    let current = in_force(all);
    if current.is_empty() {
        return String::new();
    }
    let mut out = format!(
        "## Team decisions ({} in `{DECISIONS_DIR}/`)\n\nWhat this project's team decided, committed with the code. Follow them; when the work calls for going against one, say so to the person first. Read the file for the reason before changing what it covers.\n",
        current.len()
    );
    let mut left_out = 0;
    for decision in &current {
        let when = if decision.date.is_empty() {
            String::new()
        } else {
            format!(" ({})", decision.date)
        };
        let line = format!(
            "\n- **{}**{when}: {} `{}.md`",
            one_line(&decision.title),
            gist(&decision.body),
            decision.name
        );
        if left_out > 0 || out.len() + line.len() > max_chars {
            left_out += 1;
            continue;
        }
        out.push_str(&line);
    }
    if left_out > 0 {
        out.push_str(&format!(
            "\n- …and {left_out} older, in the folder; `dcc_memory_recall` finds them by subject."
        ));
    }
    out.push('\n');
    out
}

/// The decision's page in the project's memory: one per decision, written
/// again when the decision changes, deleted when one replaces it.
pub fn page_path(decision: &ProjectDecision) -> String {
    format!("decisions/{}.md", decision.name)
}

/// The page's text: the title as its heading, then where the decision lives
/// and what it says, so a search on its subject finds it.
pub fn page_body(decision: &ProjectDecision) -> String {
    let when = if decision.date.is_empty() {
        String::new()
    } else {
        format!(", {}", decision.date)
    };
    format!(
        "# {}\n\nTeam decision ({DECISIONS_DIR}/{}.md{when}): {}\n",
        one_line(&decision.title),
        decision.name,
        decision.body.trim()
    )
}

/// A short, stable key for a text, to tell whether it changed.
pub fn content_key(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decision(name: &str, date: &str, body: &str) -> ProjectDecision {
        ProjectDecision {
            name: name.into(),
            title: format!("Título {name}"),
            date: date.into(),
            replaces: None,
            body: body.into(),
        }
    }

    #[test]
    fn a_decision_survives_its_file() {
        let mut original = decision(
            "precos",
            "2026-12-04",
            "Preços em centavos. Porque arredonda.",
        );
        original.replaces = Some("precos-reais".into());
        assert_eq!(parse("precos", &render(&original)), original);
        let plain = parse("solta", "Só texto.\n");
        assert_eq!(plain.title, "solta");
        assert_eq!(plain.date, "");
        assert_eq!(plain.replaces, None);
        assert!(!render(&plain).contains("date:"));
    }

    #[test]
    fn a_replaced_decision_leaves_the_index_and_says_so_in_the_memory() {
        let old = decision("reais", "2026-10-01", "Preços em reais com duas casas.");
        let mut new = decision("centavos", "2026-12-04", "Preços em centavos.");
        new.replaces = Some("reais".into());
        let other = decision("fila", "2026-11-01", "Fila no Trigger.dev, não no Redis.");
        let all = vec![old.clone(), new.clone(), other];
        let names: Vec<&str> = in_force(&all).iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["centavos", "fila"]);
        let index = index_text(&all, 4_000);
        assert!(
            index.contains("2 in `.devcommandcenter/decisions/`"),
            "{index}"
        );
        assert!(!index.contains("reais com duas"), "{index}");
        assert_eq!(page_path(&new), "decisions/centavos.md");
        assert_eq!(
            page_body(&new),
            "# Título centavos\n\nTeam decision (.devcommandcenter/decisions/centavos.md, 2026-12-04): Preços em centavos.\n"
        );
        assert_ne!(content_key(&page_body(&old)), content_key(&page_body(&new)));
    }

    #[test]
    fn the_index_keeps_to_its_budget_and_the_first_sentence() {
        let all: Vec<ProjectDecision> = (0..40)
            .map(|n| {
                decision(
                    &format!("d{n:02}"),
                    &format!("2026-11-{:02}", n % 28 + 1),
                    "Primeira frase v1.2 fica inteira. Segunda frase some.",
                )
            })
            .collect();
        let index = index_text(&all, 1_200);
        assert!(index.len() <= 1_400, "{}", index.len());
        assert!(
            index.contains("Primeira frase v1.2 fica inteira."),
            "{index}"
        );
        assert!(!index.contains("Segunda"), "{index}");
        assert!(index.contains("older, in the folder"), "{index}");
        assert_eq!(index_text(&[], 1_000), "");
    }
}
