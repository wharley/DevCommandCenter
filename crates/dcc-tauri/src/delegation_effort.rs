//! The reasoning effort a child runs with: what its parent asked, fitted to
//! what the model takes. It stays on the record (`budget.effort`), so a
//! follow-up thinks as hard as the first turn did.

use dcc_core::domain::agent_run::{clamp_effort, DEFAULT_EFFORT};
use dcc_core::domain::model_registry::{entries_for, resolve_alias};

use crate::agent_task::EFFORTS;

/// `requested` for `model` on `provider_id`; omitted: [`DEFAULT_EFFORT`].
/// A model only its own runtime knows takes the level as asked.
pub(crate) fn child_effort(
    provider_id: &str,
    model: Option<&str>,
    requested: Option<&str>,
) -> Result<String, String> {
    let effort = requested
        .map(|effort| effort.trim().to_lowercase())
        .filter(|effort| !effort.is_empty())
        .unwrap_or_else(|| DEFAULT_EFFORT.to_string());
    if !EFFORTS.contains(&effort.as_str()) {
        return Err(format!("effort must be one of {}", EFFORTS.join(", ")));
    }
    let entry = entries_for(provider_id).and_then(|entries| match model {
        Some(model) => {
            let canonical = resolve_alias(provider_id, model);
            entries.iter().find(|entry| entry.id == canonical)
        }
        None => entries.iter().find(|entry| entry.recommended),
    });
    Ok(match entry {
        Some(entry) if !entry.effort_levels.is_empty() => {
            let levels: Vec<String> = entry.effort_levels.iter().map(|l| l.to_string()).collect();
            clamp_effort(&effort, &levels)
        }
        _ => effort,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_asked_level_is_kept_or_fitted_to_the_model() {
        assert_eq!(child_effort("cursor", None, None).as_deref(), Ok("medium"));
        assert_eq!(
            child_effort("cursor", Some("any"), Some(" Max ")).as_deref(),
            Ok("max")
        );
        let short = entries_for("gemini").expect("catalog")[0].id;
        assert_eq!(
            child_effort("gemini", Some(short), Some("max")).as_deref(),
            Ok("high")
        );
        assert!(child_effort("codex", None, Some("huge")).is_err());
    }
}
