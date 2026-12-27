//! What the Reviewer is told of the project's rules: breaking one blocks.

use crate::domain::project_rules::{check_sentence, ProjectRule};

/// Empty when the checkout has none.
pub fn section(rules: &[ProjectRule]) -> String {
    if rules.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "Project rules (the repository's `.devcommandcenter/rules`; they always hold). A change in the diff that breaks one of them is a blocking problem: list it under the blocking label, naming the rule.\n",
    );
    for rule in rules {
        out.push_str(&format!("\n- {}", rule.title));
        if !rule.paths.is_empty() {
            out.push_str(&format!(" (applies to {})", rule.paths.join(", ")));
        }
        out.push('\n');
        if let Some(check) = check_sentence(rule) {
            out.push_str(&format!("  Check: {check}.\n"));
        }
        for line in rule.body.lines().filter(|line| !line.trim().is_empty()) {
            out.push_str(&format!("  {}\n", line.trim_end()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reviewer_reads_every_rule_as_blocking() {
        let text = section(&[ProjectRule {
            name: "checkout-nunca-trava".into(),
            title: "Checkout nunca trava".into(),
            body: "Linha 1\n\nLinha 2".into(),
            paths: vec!["src/checkout/**".into()],
            when_changed: Vec::new(),
            requires_changed: Vec::new(),
        }]);
        assert!(text.contains("blocking problem"));
        assert!(text.contains("- Checkout nunca trava (applies to src/checkout/**)"));
        assert!(text.contains("  Linha 1\n  Linha 2\n"));
        assert!(section(&[]).is_empty());
    }
}
