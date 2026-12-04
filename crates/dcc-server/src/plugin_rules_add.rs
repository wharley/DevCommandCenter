//! `dcc_rules_add`: a project rule written from the host, in the file DCC
//! reads (`.devcommandcenter/rules/<name>.md`), so it reaches every session
//! there and, with a check, is checked when each turn ends. What it is given
//! is checked before anything is written: a pattern the check cannot read
//! would make the rule silently never fire.

use std::path::Path;

use dcc_core::domain::project_rules::{check_sentence, slug, ProjectRule, RULES_BLOCK_START};
use dcc_infra::project_rules::{compile_rules, load_rules, rules_root, save_rule};
use serde_json::{json, Value};

use crate::plugin_rules::{check_folder, folder_rules, FolderRules};

pub const RULES_ADD_TOOL: &str = "dcc_rules_add";

pub fn definition() -> Value {
    let patterns =
        |what: &str| json!({ "type": "array", "items": { "type": "string" }, "description": what });
    json!({
        "name": RULES_ADD_TOOL,
        "description": "Add a project rule (`.devcommandcenter/rules/`): what must always hold in this project, given to every session here and, with a check, checked with no model when each turn ends (\"when src/** changes, a test must change too\"). Show the person the rule and write it only once they agree. Patterns are relative to the project's root: `*` within a folder, `**` across folders, `?` one character; a pattern with no `/` matches a file name anywhere (`*.test.ts`), one ending in `/` a whole folder. No braces or commas.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "title": { "type": "string", "description": "A short name for the rule, in the person's language." },
                "instruction": { "type": "string", "description": "What the agent must do, in plain words: the rule's text every session reads." },
                "when_changed": patterns("The check: a change to one of these files..."),
                "requires_changed": patterns("...needs a change to one of these too. Leave both out for a rule that is only an instruction."),
                "path": { "type": "string", "description": "The folder you work in, when it is not the session's (absolute, or relative to it)." }
            },
            "required": ["title", "instruction"],
            "additionalProperties": false
        }
    })
}

/// The tool's text, and whether it is an error.
pub fn call(arguments: &Value, folder: &Path, db_path: &Path) -> (String, bool) {
    let rule = match rule_from(arguments) {
        Ok(rule) => rule,
        Err(error) => return (error, true),
    };
    let FolderRules {
        project,
        checkout,
        rules,
    } = folder_rules(folder, db_path);
    // Where the rules are read from: a worktree made before the first rule
    // was committed reads the project's folder.
    let target = dcc_infra::project_rules::rules_source(&checkout, &project.root_path).to_string();
    if let Some(same) = rules
        .iter()
        .find(|old| slug(&old.title) == slug(&rule.title))
    {
        return (
            format!(
                "The project already has the rule \"{}\" (`{}/{}.md`). Pick another title, or edit that file.",
                same.title,
                rules_root(&target).display(),
                same.name
            ),
            true,
        );
    }
    let name = match save_rule(&target, rule.clone()) {
        Ok(name) => name,
        Err(error) => return (error, true),
    };
    if given_in_instruction_files(&target) {
        if let Err(error) = compile_rules(&target) {
            eprintln!("[DCC] could not update the rules in the instruction files: {error}");
        }
    }
    // The file as the check will read it, to be sure it says what was asked.
    let saved = load_rules(&target)
        .into_iter()
        .find(|saved| saved.name == name);
    match saved {
        Some(saved)
            if ProjectRule {
                name: name.clone(),
                ..rule
            } == saved =>
        {
            (said(&saved, &rules_root(&target), folder, db_path), false)
        }
        _ => (
            format!(
                "The rule `{name}` did not read back as written: check `{}` by hand.",
                rules_root(&target).display()
            ),
            true,
        ),
    }
}

fn rule_from(arguments: &Value) -> Result<ProjectRule, String> {
    let text = |key: &str| arguments[key].as_str().unwrap_or("").trim().to_string();
    let title = text("title")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let body = text("instruction");
    if title.is_empty() || body.is_empty() {
        return Err("A rule needs a `title` and an `instruction`.".into());
    }
    let when_changed = patterns(&arguments["when_changed"])?;
    let requires_changed = patterns(&arguments["requires_changed"])?;
    if !when_changed.is_empty() && requires_changed.is_empty() {
        return Err("`when_changed` needs `requires_changed`: what must change too.".into());
    }
    Ok(ProjectRule {
        title,
        body,
        when_changed,
        requires_changed,
        ..ProjectRule::default()
    })
}

/// A list of patterns (or one comma-separated string), each one the check
/// can read: relative, inside the project, one line, no braces.
fn patterns(value: &Value) -> Result<Vec<String>, String> {
    let items: Vec<String> = match value {
        Value::Null => Vec::new(),
        Value::String(text) => text.split(',').map(str::to_string).collect(),
        Value::Array(items) => items
            .iter()
            .map(|item| item.as_str().map(str::to_string).ok_or("patterns are text"))
            .collect::<Result<_, _>>()?,
        _ => return Err("Patterns go in a list of text.".into()),
    };
    let mut out = Vec::new();
    for item in items
        .iter()
        .map(|item| item.trim())
        .filter(|item| !item.is_empty())
    {
        let bad = if item.starts_with('/') || item.contains(":\\") {
            Some("is absolute; patterns are relative to the project's root")
        } else if item.split('/').any(|part| part == "..") {
            Some("leaves the project")
        } else if item.contains(['{', '}', ',', '\n', '\r', '[', ']']) {
            Some("uses braces, brackets or a comma, which the check does not read; write one pattern per item")
        } else {
            None
        };
        if let Some(why) = bad {
            return Err(format!("The pattern `{item}` {why}."));
        }
        out.push(item.to_string());
    }
    Ok(out)
}

/// DCC wrote the rules into the files every host reads; they keep up.
fn given_in_instruction_files(checkout: &str) -> bool {
    ["CLAUDE.md", "AGENTS.md", "GEMINI.md"].iter().any(|file| {
        std::fs::read_to_string(Path::new(checkout).join(file))
            .is_ok_and(|text| text.contains(RULES_BLOCK_START))
    })
}

fn said(rule: &ProjectRule, root: &Path, folder: &Path, db_path: &Path) -> String {
    let file = root.join(format!("{}.md", rule.name));
    let mut lines = vec![format!(
        "Rule \"{}\" saved in `{}`.",
        rule.title,
        file.display()
    )];
    match check_sentence(rule) {
        Some(check) => {
            lines.push(format!("Its check, from the end of this turn on: {check}."));
            let now = check_folder(folder, db_path);
            if let Some(miss) = now.misses.iter().find(|miss| miss.name == rule.name) {
                lines.push(format!(
                    "The changes not committed yet already miss it ({}): this turn ends asked for them.",
                    miss.files.join(", ")
                ));
            }
        }
        None => lines.push("It is an instruction only, with no check.".into()),
    }
    lines.push(
        "New sessions here read it. Commit the file for the rest of the team to get it.".into(),
    );
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git_folder() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(dir.path())
            .status()
            .unwrap();
        dir
    }

    #[test]
    fn a_rule_with_a_check_is_written_as_dcc_reads_it() {
        let dir = git_folder();
        let db = dir.path().join("none.sqlite");
        let (text, error) = call(
            &json!({ "title": "Código vem com teste", "instruction": "Every change to src comes with its test.",
                "when_changed": ["src/**"], "requires_changed": ["*.test.ts", "tests/"] }),
            dir.path(),
            &db,
        );
        assert!(!error, "{text}");
        assert!(text.contains("from the end of this turn on"), "{text}");
        let rules = load_rules(&dir.path().to_string_lossy());
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].name, "codigo-vem-com-teste");
        assert_eq!(rules[0].requires_changed, vec!["*.test.ts", "tests/"]);

        let (again, error) = call(
            &json!({ "title": "codigo vem com teste", "instruction": "x" }),
            dir.path(),
            &db,
        );
        assert!(error && again.contains("already has"), "{again}");
    }

    #[test]
    fn patterns_the_check_cannot_read_are_refused() {
        for bad in ["/src/**", "../other/*", "src/{a,b}.ts", "src/[ab].ts"] {
            let input = json!({ "title": "t", "instruction": "i",
                "when_changed": [bad], "requires_changed": ["tests/"] });
            assert!(rule_from(&input).is_err(), "{bad}");
        }
        let half = json!({ "title": "t", "instruction": "i", "when_changed": "src/**" });
        assert!(rule_from(&half).is_err());
        let plain = rule_from(&json!({ "title": "t", "instruction": "i" })).unwrap();
        assert!(!plain.has_check());
    }
}
