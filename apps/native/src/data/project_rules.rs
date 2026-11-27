//! Project rules (Skills › Regras): read here from the checkout
//! (`dcc_infra::project_rules`), every write sent to the desktop
//! (`/api/v1/rules/*`) so it runs in the workspace's mutation queue and
//! rewrites the agents' instruction files.

use dcc_core::domain::project_rules::{ProjectRule, split_list};
use serde_json::json;

use super::desktop_api::{ApiError, DesktopApi};

/// A list field as the form shows it: comma-separated.
pub fn joined(items: &[String]) -> String {
    items.join(", ")
}

/// The form's fields as a rule; `name` empty for a new one.
pub fn from_fields(
    name: &str,
    title: &str,
    body: &str,
    paths: &str,
    when_changed: &str,
    requires_changed: &str,
) -> ProjectRule {
    ProjectRule {
        name: name.to_string(),
        title: title.trim().to_string(),
        body: body.trim().to_string(),
        paths: split_list(paths),
        when_changed: split_list(when_changed),
        requires_changed: split_list(requires_changed),
    }
}

/// The "tests with the code" example: its text comes in the person's language.
pub fn tests_example(title: &str, body: &str) -> ProjectRule {
    ProjectRule {
        name: String::new(),
        title: title.to_string(),
        body: body.to_string(),
        paths: Vec::new(),
        when_changed: split_list("src/**, app/**, lib/**, apps/**, packages/**"),
        requires_changed: split_list("*.test.*, *.spec.*, __tests__/, tests/, test/, e2e/"),
    }
}

/// The "a critical flow never blocks" example: text only, where it applies.
pub fn critical_flow_example(title: &str, body: &str) -> ProjectRule {
    ProjectRule {
        name: String::new(),
        title: title.to_string(),
        body: body.to_string(),
        paths: split_list("src/checkout/**"),
        when_changed: Vec::new(),
        requires_changed: Vec::new(),
    }
}

/// What the Reviewer is told of the project's rules: breaking one blocks.
/// Empty when the checkout has none.
pub fn review_section(root: &str) -> String {
    if root.trim().is_empty() {
        return String::new();
    }
    review_text(&dcc_infra::project_rules::load_rules(root))
}

fn review_text(rules: &[ProjectRule]) -> String {
    if rules.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "Project rules (the repository's `.devcommandcenter/rules`; they always hold). A change in the diff that breaks one of them is a blocking problem: list it under the blocking label, naming the rule.\n",
    );
    for rule in rules {
        out.push_str(&format!("\n- {}", rule.title));
        if !rule.paths.is_empty() {
            out.push_str(&format!(" (applies to {})", joined(&rule.paths)));
        }
        out.push('\n');
        if let Some(check) = dcc_core::domain::project_rules::check_sentence(rule) {
            out.push_str(&format!("  Check: {check}.\n"));
        }
        for line in rule.body.lines().filter(|line| !line.trim().is_empty()) {
            out.push_str(&format!("  {}\n", line.trim_end()));
        }
    }
    out
}

impl DesktopApi {
    /// Saves the rule and rewrites the agents' files; the name it took.
    pub fn rules_save(
        &self,
        root: &str,
        task: &str,
        rule: &ProjectRule,
    ) -> Result<String, ApiError> {
        self.post(
            "/api/v1/rules/save",
            &json!({ "checkoutRoot": root, "workspaceId": task, "rule": rule }),
        )
        .map(|value| {
            value
                .get("name")
                .and_then(|name| name.as_str())
                .unwrap_or_default()
                .to_string()
        })
    }

    pub fn rules_delete(&self, root: &str, task: &str, name: &str) -> Result<(), ApiError> {
        self.post(
            "/api/v1/rules/delete",
            &json!({ "checkoutRoot": root, "workspaceId": task, "name": name }),
        )
        .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_form_reads_lists_and_the_examples_carry_a_check() {
        let rule = from_fields("", " Título ", "texto\n", "src/a/**, ,b/", "", "*.test.*");
        assert_eq!(rule.title, "Título");
        assert_eq!(rule.paths, vec!["src/a/**".to_string(), "b/".to_string()]);
        assert!(rule.has_check());
        assert_eq!(joined(&rule.paths), "src/a/**, b/");
        assert!(tests_example("t", "b").has_check());
        assert!(!critical_flow_example("t", "b").has_check());
    }

    #[test]
    fn the_reviewer_reads_every_rule_as_blocking() {
        let text = review_text(&[critical_flow_example(
            "Checkout nunca trava",
            "Linha 1\n\nLinha 2",
        )]);
        assert!(text.contains("blocking problem"));
        assert!(text.contains("- Checkout nunca trava (applies to src/checkout/**)"));
        assert!(text.contains("  Linha 1\n  Linha 2\n"));
        assert!(review_text(&[]).is_empty());
        assert!(review_section("").is_empty());
    }
}
