//! DCC's reviewer for the plugin of Claude Code or Codex
//! (`dcc_review_changes`): a read-only review of a folder's changes by the
//! house reviewer, with its method, its notes for the project and the
//! project's rules, on the provider and model the person gave it in DCC
//! (Claude Code's default when DCC never ran here). The written review comes
//! back; it opens with the line that decides.
use super::*;
use dcc_core::domain::agent::{ReviewerPresetText, REVIEWER_PRESET};
use dcc_core::domain::project_rules::render_block;
use dcc_core::ports::ProviderRuntimeConfig;

use crate::plugin_diff::{collect, ChangeSet};

/// The house reviewer's provider when the person never chose one.
const DEFAULT_PROVIDER: &str = "claude_code";
/// What fits a review's prompt; the rest the reviewer reads from the files.
const MAX_PATCH_CHARS: usize = 90_000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ReviewInput {
    folder: String,
    #[serde(default)]
    base: Option<String>,
}

pub(super) async fn review(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<ReviewInput>,
) -> Result<Json<Value>, HttpApiError> {
    let folder = std::path::PathBuf::from(input.folder.trim());
    if !folder.is_absolute() || !folder.is_dir() {
        return Err(HttpApiError::bad_request(
            "folder must be an existing absolute path",
        ));
    }
    let base = input.base.clone();
    let (project, checkout, changes, rules) = tokio::task::spawn_blocking(move || {
        let project = crate::plugin_project::folder_project(
            &folder,
            &crate::plugin_project::default_db_path(),
        );
        let checkout = crate::plugin_project::git_toplevel(&folder)
            .ok_or_else(|| "this folder is not in a Git repository".to_string())?;
        let changes = collect(
            std::path::Path::new(&checkout),
            base.as_deref(),
            MAX_PATCH_CHARS,
        )?;
        let source = dcc_infra::project_rules::rules_source(&checkout, &project.root_path);
        let rules = render_block(&dcc_infra::project_rules::load_rules(source));
        Ok::<_, String>((project, checkout, changes, rules))
    })
    .await
    .map_err(|error| HttpApiError::internal(error.to_string()))?
    .map_err(HttpApiError::bad_request)?;
    if changes.files.is_empty() {
        return Ok(Json(json!({
            "review": format!("Nothing to review: no {} in {checkout}.", changes.scope.trim_start_matches("the ")),
            "files": 0,
        })));
    }

    let reviewer = backend
        .sessions
        .list_resident_agents(&ReviewerPresetText::default())
        .map_err(|error| HttpApiError::internal(error.to_string()))?
        .into_iter()
        .find(|agent| agent.preset.as_deref() == Some(REVIEWER_PRESET))
        .ok_or_else(|| HttpApiError::internal("DCC has no reviewer"))?;
    let memory_project = backend
        .sessions
        .memory_project_of_root(&checkout)
        .ok()
        .flatten()
        .unwrap_or_else(|| project.project_id.clone());
    let memory = backend
        .sessions
        .agent_memory_block(&reviewer.id, Some(&memory_project), false)
        .ok()
        .flatten();
    let prompt = review_prompt(
        &reviewer.review_brief(),
        memory.as_deref(),
        &rules,
        &changes,
    );
    let provider = reviewer
        .provider_id
        .clone()
        .filter(|provider| !provider.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_PROVIDER.to_string());
    let runtime = reviewer
        .account_id
        .clone()
        .map(|account_id| ProviderRuntimeConfig {
            account_id: Some(account_id),
            ..Default::default()
        });
    let review = backend
        .sessions
        .run_ephemeral_read_only_turn(
            checkout.clone(),
            provider.clone(),
            reviewer.model.clone(),
            runtime,
            reviewer.effort.clone(),
            prompt,
        )
        .await
        .map_err(|error| HttpApiError::service_unavailable(error.to_string()))?;
    Ok(Json(json!({
        "review": review.trim(),
        "reviewer": reviewer.name,
        "provider": provider,
        "model": reviewer.model,
        "scope": changes.scope,
        "files": changes.files.len(),
    })))
}

/// The reviewer's method, its notes, the project's rules, then the changes.
fn review_prompt(brief: &str, memory: Option<&str>, rules: &str, changes: &ChangeSet) -> String {
    let mut parts = vec![brief.trim().to_string()];
    if let Some(memory) = memory.map(str::trim).filter(|memory| !memory.is_empty()) {
        parts.push(memory.to_string());
    }
    if !rules.trim().is_empty() {
        parts.push(format!(
            "{}\n\nBreaking one of these rules is a major finding: name the rule.",
            rules.trim()
        ));
    }
    let cut = if changes.truncated {
        "\n\nThe patch below was cut to fit: read the rest of the changed files from the checkout."
    } else {
        ""
    };
    parts.push(format!(
        "This review is of {} in this checkout ({} files: {}). The patch is below; you can read any file of the checkout for context. You cannot run, edit or publish anything.{cut}\n\n```diff\n{}\n```",
        changes.scope,
        changes.files.len(),
        changes.files.join(", "),
        changes.patch.trim_end()
    ));
    parts.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changes(truncated: bool) -> ChangeSet {
        ChangeSet {
            scope: "the changes not committed yet".into(),
            files: vec!["cart.ts".into()],
            patch: "+export const total = 2;\n".into(),
            truncated,
        }
    }

    #[test]
    fn the_prompt_carries_method_notes_rules_and_the_patch() {
        let prompt = review_prompt(
            "METHOD",
            Some("NOTES"),
            "## Project rules\n### Testes",
            &changes(false),
        );
        let method = prompt.find("METHOD").unwrap();
        let notes = prompt.find("NOTES").unwrap();
        let rules = prompt.find("### Testes").unwrap();
        let patch = prompt.find("+export const total = 2;").unwrap();
        assert!(method < notes && notes < rules && rules < patch, "{prompt}");
        assert!(prompt.contains("Breaking one of these rules is a major finding"));
        assert!(prompt.contains("(1 files: cart.ts)"));
        assert!(!prompt.contains("was cut to fit"));
    }

    #[test]
    fn without_notes_or_rules_only_the_method_and_patch_go() {
        let prompt = review_prompt("METHOD", None, "", &changes(true));
        assert!(!prompt.contains("Breaking one of these rules"));
        assert!(prompt.contains("was cut to fit"));
        assert!(prompt.starts_with("METHOD\n\nThis review is of the changes not committed yet"));
    }
}
