//! A3: a new worktree gets the project's `node_modules` (from its checkout,
//! else from another of its worktrees) when the lockfiles match: a
//! copy-on-write clone, or a full copy on a server whose disk cannot clone. The clone runs after the task is created; its progress
//! and outcome live as one step of the task's setup report, read by the
//! composer's rail ("Dependências prontas").

use serde::{Deserialize, Serialize};

use super::workspace::{WorkspaceSetupStatus, WorkspaceSetupStepReport};

/// The setup step's `command`.
pub const STEP_COMMAND: &str = "clone_dependencies";

/// Why nothing was copied, when the person would expect it to be.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipReason {
    /// A lockfile differs between the checkout and the worktree.
    LockfileChanged,
    /// The worktree is on another disk: a clone there would be a full copy.
    OtherDisk,
    /// Past the deadline.
    TooSlow,
    /// A link inside points outside the worktree.
    UnsafeLinks,
    /// A full copy would leave the disk short.
    NoSpace,
}

/// How the folder came.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloneKind {
    Apfs,
    Reflink,
    /// A copy that takes its whole size on disk.
    Copy,
}

/// The step's state, kept as JSON in its `detail`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DependencyClone {
    Copying {
        /// Unix seconds.
        at: i64,
    },
    Ready {
        folders: usize,
        millis: u64,
        /// Another worktree of the project it came from, when the
        /// project's checkout could not serve.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<String>,
        /// None in a step written before it was kept.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<CloneKind>,
        at: i64,
    },
    Skipped {
        reason: SkipReason,
        /// The lockfile that changed, as a path in the repository.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<String>,
        at: i64,
    },
}

impl DependencyClone {
    pub fn at(&self) -> i64 {
        match self {
            Self::Copying { at } | Self::Ready { at, .. } | Self::Skipped { at, .. } => *at,
        }
    }

    pub fn step(&self, source_path: &str) -> WorkspaceSetupStepReport {
        WorkspaceSetupStepReport {
            label: "Clone dependencies".to_string(),
            command: STEP_COMMAND.to_string(),
            source_path: source_path.to_string(),
            status: match self {
                Self::Copying { .. } => WorkspaceSetupStatus::Pending,
                Self::Ready { .. } => WorkspaceSetupStatus::Completed,
                Self::Skipped { .. } => WorkspaceSetupStatus::Skipped,
            },
            detail: serde_json::to_string(self).ok(),
        }
    }

    pub fn from_step(step: &WorkspaceSetupStepReport) -> Option<Self> {
        if step.command != STEP_COMMAND {
            return None;
        }
        serde_json::from_str(step.detail.as_deref()?).ok()
    }

    pub fn from_steps(steps: &[WorkspaceSetupStepReport]) -> Option<Self> {
        steps.iter().find_map(Self::from_step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_survives_the_step() {
        let states = [
            DependencyClone::Copying { at: 10 },
            DependencyClone::Ready {
                folders: 3,
                millis: 2140,
                from: None,
                kind: None,
                at: 12,
            },
            DependencyClone::Ready {
                folders: 1,
                millis: 900,
                from: Some("/w/older".into()),
                kind: Some(CloneKind::Copy),
                at: 13,
            },
            DependencyClone::Skipped {
                reason: SkipReason::LockfileChanged,
                file: Some("yarn.lock".into()),
                at: 11,
            },
        ];
        for state in states {
            let step = state.step("/repo");
            assert_eq!(DependencyClone::from_steps(&[step]), Some(state));
        }
    }

    #[test]
    fn other_steps_are_not_read() {
        let mut step = DependencyClone::Copying { at: 1 }.step("/repo");
        step.command = "refresh_repository_forge_metadata".into();
        assert_eq!(DependencyClone::from_step(&step), None);
    }
}
