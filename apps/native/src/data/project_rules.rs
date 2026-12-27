//! Project rules (Skills › Regras): read here from the checkout
//! (`dcc_infra::project_rules`), every write sent to the desktop
//! (`/api/v1/rules/*`) so it runs in the workspace's mutation queue and
//! rewrites the agents' instruction files.

use dcc_core::domain::project_rules::{ProjectRule, split_list};
use serde_json::json;

use super::desktop_api::{ApiError, DesktopApi};
use super::task_git::rules_inputs;
use super::task_place::TaskPlace;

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
/// Empty when the checkout has none. Off the UI thread: a machine's are
/// read there.
pub fn review_section(root: &str) -> String {
    let rules = match TaskPlace::of(root, None) {
        None => return String::new(),
        Some(place) if place.is_local() => dcc_infra::project_rules::load_rules(root),
        Some(place) => rules_inputs(&place, root)
            .map(|(rules, _)| rules)
            .unwrap_or_default(),
    };
    dcc_core::domain::pr_review::rules::section(&rules)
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
}
