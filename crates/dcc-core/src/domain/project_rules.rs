//! Project rules: what always holds in a project ("the checkout never blocks
//! a sale", "every change comes with its tests"), written by the person, one
//! file each in `.devcommandcenter/rules/<name>.md`. Unlike a skill, which a
//! model reads when it thinks it applies, a rule reaches every agent on every
//! turn: DCC writes them into the instruction file each CLI always reads
//! (`dcc_infra::project_rules`). A rule may also carry a check DCC runs with
//! no model when a turn ends (`project_rules_check`).

use serde::{Deserialize, Serialize};

/// Where rules live in a checkout, next to the skills' source.
pub const RULES_DIR: &str = ".devcommandcenter/rules";
/// The managed block's markers inside `CLAUDE.md`, `AGENTS.md` and `GEMINI.md`.
pub const RULES_BLOCK_START: &str = "<!-- dcc:rules:start -->";
pub const RULES_BLOCK_END: &str = "<!-- dcc:rules:end -->";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRule {
    /// The file's stem: a lower-kebab slug, stable across edits.
    pub name: String,
    pub title: String,
    #[serde(default)]
    pub body: String,
    /// Where it applies; empty: the whole project.
    #[serde(default)]
    pub paths: Vec<String>,
    /// The check: a change to these (`paths` when empty)...
    #[serde(default)]
    pub when_changed: Vec<String>,
    /// ...needs a change to one of these too. Empty: no check.
    #[serde(default)]
    pub requires_changed: Vec<String>,
}

impl ProjectRule {
    pub fn has_check(&self) -> bool {
        !self.requires_changed.is_empty()
    }

    /// What starts the check: `when_changed`, else where the rule applies.
    pub fn trigger(&self) -> &[String] {
        if self.when_changed.is_empty() {
            &self.paths
        } else {
            &self.when_changed
        }
    }
}

/// A title as a file name: lower-case ASCII words joined by hyphens, accents
/// dropped ("Checkout não trava" → `checkout-nao-trava`).
pub fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            other => other,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let mut out: String = out.trim_end_matches('-').chars().take(48).collect();
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "rule".to_string()
    } else {
        out
    }
}

/// A frontmatter list: comma-separated, blanks dropped.
pub fn split_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .collect()
}

/// Reads a rule file; a file with no frontmatter is all body, titled by its name.
pub fn parse(name: &str, raw: &str) -> ProjectRule {
    let raw = raw.trim_start_matches('\u{feff}');
    let (front, body) = raw
        .strip_prefix("---")
        .and_then(|rest| rest.split_once("\n---"))
        .map(|(front, body)| (front, body.trim_start_matches(['\r', '\n'])))
        .unwrap_or(("", raw));
    let value = |key: &str| {
        front.lines().find_map(|line| {
            let (found, value) = line.split_once(':')?;
            (found.trim() == key).then(|| value.trim().to_string())
        })
    };
    ProjectRule {
        name: name.to_string(),
        title: value("title")
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| name.to_string()),
        body: body.trim().to_string(),
        paths: value("paths").map(|v| split_list(&v)).unwrap_or_default(),
        when_changed: value("when-changed")
            .map(|v| split_list(&v))
            .unwrap_or_default(),
        requires_changed: value("requires-changed")
            .map(|v| split_list(&v))
            .unwrap_or_default(),
    }
}

/// The rule's file: frontmatter with only what is set, then the text.
pub fn render(rule: &ProjectRule) -> String {
    let mut out = format!("---\ntitle: {}\n", one_line(&rule.title));
    for (key, list) in [
        ("paths", &rule.paths),
        ("when-changed", &rule.when_changed),
        ("requires-changed", &rule.requires_changed),
    ] {
        if !list.is_empty() {
            out.push_str(&format!("{key}: {}\n", list.join(", ")));
        }
    }
    out.push_str("---\n\n");
    out.push_str(rule.body.trim());
    out.push('\n');
    out
}

fn one_line(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn code_list(items: &[String]) -> String {
    items
        .iter()
        .map(|item| format!("`{item}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The check in words, for the agents and the screen alike.
pub fn check_sentence(rule: &ProjectRule) -> Option<String> {
    if !rule.has_check() {
        return None;
    }
    let when = if rule.trigger().is_empty() {
        "any file".to_string()
    } else {
        code_list(rule.trigger())
    };
    Some(format!(
        "when {when} changes, one of {} must change too",
        code_list(&rule.requires_changed)
    ))
}

/// What goes between the markers: every rule, for every agent.
pub fn render_block(rules: &[ProjectRule]) -> String {
    if rules.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "## Project rules (managed by Dev Command Center: edit them in DCC › Skills › Rules)\n\nThese always apply, to every change in this project. When what you are asked to do would break one, stop and ask the person before doing it.\n",
    );
    for rule in rules {
        out.push_str(&format!("\n### {}\n", one_line(&rule.title)));
        if !rule.paths.is_empty() {
            out.push_str(&format!("Applies to: {}\n", code_list(&rule.paths)));
        }
        if let Some(check) = check_sentence(rule) {
            out.push_str(&format!("DCC checks it when your turn ends: {check}.\n"));
        }
        if !rule.body.trim().is_empty() {
            out.push('\n');
            out.push_str(rule.body.trim());
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule() -> ProjectRule {
        ProjectRule {
            name: "testes".into(),
            title: "Testes junto com o código".into(),
            body: "Teste o caminho de erro.".into(),
            paths: vec![],
            when_changed: vec!["src/**".into()],
            requires_changed: vec!["**/*.test.*".into(), "e2e/**".into()],
        }
    }

    #[test]
    fn titles_become_stable_file_names() {
        assert_eq!(
            slug("Checkout não trava a venda!"),
            "checkout-nao-trava-a-venda"
        );
        assert_eq!(slug("  ---  "), "rule");
        assert!(slug(&"a b ".repeat(40)).len() <= 48);
        assert!(!slug(&"ab ".repeat(40)).ends_with('-'));
    }

    #[test]
    fn a_rule_survives_its_file() {
        let rule = rule();
        assert_eq!(parse("testes", &render(&rule)), rule);
        let plain = parse("solta", "Só texto.\n");
        assert_eq!(plain.title, "solta");
        assert_eq!(plain.body, "Só texto.");
        assert!(!plain.has_check());
        assert!(!render(&plain).contains("paths:"));
    }

    #[test]
    fn the_check_starts_where_the_rule_applies_by_default() {
        let mut rule = rule();
        rule.when_changed.clear();
        rule.paths = vec!["src/checkout/**".into()];
        assert_eq!(rule.trigger(), ["src/checkout/**".to_string()]);
        assert!(check_sentence(&rule).unwrap().contains("`src/checkout/**`"));
    }

    #[test]
    fn the_block_lists_every_rule_with_its_check() {
        let block = render_block(&[rule()]);
        assert!(block.contains("### Testes junto com o código"));
        assert!(block.contains("DCC checks it when your turn ends: when `src/**` changes"));
        assert!(block.contains("Teste o caminho de erro."));
        assert_eq!(render_block(&[]), "");
    }
}
