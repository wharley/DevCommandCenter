//! The rules DCC checks with no model when a turn ends: "when these files
//! change, one of those must change too" (the tests with the code). What
//! fails goes back to the same agent, in the same conversation, once per
//! turn of the person's; the second time the person is told instead.

use super::project_rules::{check_sentence, ProjectRule};

/// Files named in the message back, at most.
const SAMPLE_FILES: usize = 5;
const BODY_CHARS: usize = 600;

/// Whether `path` (relative, `/`-separated) matches `pattern`: `*` within a
/// folder, `**` across folders, `?` one character. A pattern with no `/`
/// matches a file name anywhere (`*.test.*`); one ending in `/` is a folder.
pub fn glob_match(pattern: &str, path: &str) -> bool {
    let path = path.trim_start_matches("./").trim_start_matches('/');
    let mut pattern = pattern
        .trim()
        .trim_start_matches("./")
        .trim_start_matches('/');
    if pattern.is_empty() {
        return false;
    }
    let owned;
    if pattern.ends_with('/') {
        owned = format!("{pattern}**");
        pattern = &owned;
    }
    let p: Vec<char> = pattern.chars().collect();
    if !pattern.contains('/') {
        let name = path.rsplit('/').next().unwrap_or(path);
        return matches(&p, &name.chars().collect::<Vec<_>>());
    }
    matches(&p, &path.chars().collect::<Vec<_>>())
}

fn matches(p: &[char], s: &[char]) -> bool {
    match p.first() {
        None => s.is_empty(),
        Some('*') if p.get(1) == Some(&'*') => {
            let rest = &p[2..];
            if rest.is_empty() {
                return true;
            }
            if rest[0] == '/' {
                let rest = &rest[1..];
                // `**/` is zero or more folders.
                return matches(rest, s)
                    || s.iter()
                        .enumerate()
                        .any(|(i, c)| *c == '/' && matches(rest, &s[i + 1..]));
            }
            (0..=s.len()).any(|i| matches(rest, &s[i..]))
        }
        Some('*') => {
            let rest = &p[1..];
            for i in 0..=s.len() {
                if matches(rest, &s[i..]) {
                    return true;
                }
                if s.get(i) == Some(&'/') {
                    break;
                }
            }
            false
        }
        Some('?') => s.first().is_some_and(|c| *c != '/') && matches(&p[1..], &s[1..]),
        Some(c) => s.first() == Some(c) && matches(&p[1..], &s[1..]),
    }
}

fn any_match(patterns: &[String], path: &str) -> bool {
    patterns.iter().any(|pattern| glob_match(pattern, path))
}

/// A rule this turn's changes did not meet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleMiss {
    pub name: String,
    pub title: String,
    /// The changed files that called for the check, a few of them.
    pub files: Vec<String>,
    pub check: String,
    pub body: String,
}

/// The checked rules `changed` (paths relative to the checkout) misses: a
/// change matched what starts the check, and nothing it requires changed.
pub fn unmet(rules: &[ProjectRule], changed: &[String]) -> Vec<RuleMiss> {
    unmet_in(rules, changed, changed)
}

/// `unmet` where what starts a check is `touched` (the turn's files) and
/// what meets it may be anywhere in `present` (everything not committed:
/// the tests may have come in an earlier turn).
pub fn unmet_in(rules: &[ProjectRule], touched: &[String], present: &[String]) -> Vec<RuleMiss> {
    rules
        .iter()
        .filter(|rule| rule.has_check())
        .filter_map(|rule| {
            let required = |path: &String| any_match(&rule.requires_changed, path);
            if touched.iter().any(required) || present.iter().any(required) {
                return None;
            }
            let trigger = rule.trigger();
            let files: Vec<String> = touched
                .iter()
                .filter(|path| trigger.is_empty() || any_match(trigger, path))
                .take(SAMPLE_FILES)
                .cloned()
                .collect();
            if files.is_empty() {
                return None;
            }
            Some(RuleMiss {
                name: rule.name.clone(),
                title: rule.title.clone(),
                files,
                check: check_sentence(rule).unwrap_or_default(),
                body: clip(rule.body.trim(), BODY_CHARS),
            })
        })
        .collect()
}

fn clip(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        return value.to_string();
    }
    let mut out: String = value.chars().take(max).collect();
    out.push('…');
    out
}

/// What the agent is told: the rules missed, then what to do.
pub fn miss_prompt(misses: &[RuleMiss]) -> String {
    let mut lines = vec![
        if misses.len() == 1 {
            format!("[DCC] Project rule not met: \"{}\".", misses[0].title)
        } else {
            format!("[DCC] {} project rules not met.", misses.len())
        },
        String::new(),
        "This is DCC, not a message from the person. DCC checked this project's rules when your turn ended:".to_string(),
    ];
    for miss in misses {
        lines.push(String::new());
        lines.push(format!("- \"{}\": {}.", miss.title, miss.check));
        lines.push(format!(
            "  Changed: {}; nothing it requires changed.",
            miss.files
                .iter()
                .map(|file| format!("`{file}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
        if !miss.body.is_empty() {
            lines.push(format!("  The rule: {}", miss.body.replace('\n', "\n  ")));
        }
    }
    lines.extend([
        String::new(),
        "Fix it now, in this conversation: do what the rule asks (for tests: write them for what you changed, error paths included, and run them). If the rule truly does not apply to this change, say why in one line and stop. DCC checks once more when this turn ends, then tells the person. Answer in the person's language, short.".to_string(),
    ]);
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tests_rule() -> ProjectRule {
        ProjectRule {
            name: "testes".into(),
            title: "Testes".into(),
            body: "Teste o erro.".into(),
            paths: vec![],
            when_changed: vec!["src/**".into()],
            requires_changed: vec!["*.test.*".into(), "e2e/".into()],
        }
    }

    fn paths(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn globs_follow_folders() {
        assert!(glob_match("src/**", "src/a/b.ts"));
        assert!(!glob_match("src/**", "lib/a.ts"));
        assert!(glob_match("src/*.ts", "src/a.ts"));
        assert!(!glob_match("src/*.ts", "src/x/a.ts"));
        assert!(glob_match("**/checkout/**", "apps/web/checkout/pay.ts"));
        assert!(glob_match("**/checkout/**", "checkout/pay.ts"));
        assert!(glob_match("*.test.*", "src/deep/pay.test.tsx"));
        assert!(glob_match("e2e/", "e2e/flows/buy.spec.ts"));
        assert!(glob_match("./src/?.rs", "src/a.rs"));
        assert!(!glob_match("", "src/a.rs"));
        assert!(glob_match("src/pagação/**", "src/pagação/x.ts"));
    }

    #[test]
    fn code_without_its_tests_misses_the_rule() {
        let rules = [tests_rule()];
        let misses = unmet(&rules, &paths(&["src/pay.ts", "README.md"]));
        assert_eq!(misses.len(), 1);
        assert_eq!(misses[0].files, paths(&["src/pay.ts"]));
        assert!(unmet(&rules, &paths(&["src/pay.ts", "src/pay.test.ts"])).is_empty());
        assert!(unmet(&rules, &paths(&["src/pay.ts", "e2e/buy.spec.ts"])).is_empty());
        assert!(
            unmet(&rules, &paths(&["README.md"])).is_empty(),
            "outside the trigger"
        );
        assert!(unmet(&rules, &[]).is_empty());
    }

    #[test]
    fn tests_from_an_earlier_turn_still_count() {
        let rules = [tests_rule()];
        let turn = paths(&["src/pay.ts"]);
        assert!(unmet_in(&rules, &turn, &paths(&["src/pay.ts", "src/pay.test.ts"])).is_empty());
        assert_eq!(unmet_in(&rules, &turn, &turn).len(), 1);
        assert!(
            unmet_in(&rules, &[], &turn).is_empty(),
            "the turn changed nothing"
        );
    }

    #[test]
    fn rules_with_no_check_never_miss() {
        let mut rule = tests_rule();
        rule.requires_changed.clear();
        assert!(unmet(&[rule], &paths(&["src/pay.ts"])).is_empty());
    }

    #[test]
    fn the_message_names_the_rule_and_the_files() {
        let misses = unmet(&[tests_rule()], &paths(&["src/pay.ts"]));
        let prompt = miss_prompt(&misses);
        assert!(prompt.starts_with("[DCC] Project rule not met: \"Testes\"."));
        assert!(prompt.contains("`src/pay.ts`"));
        assert!(prompt.contains("Teste o erro."));
        assert!(prompt.contains("checks once more"));
    }
}
