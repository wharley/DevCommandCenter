//! What the conversation's "Detalhes da tarefa" card shows of the delivery
//! (`conversation::details_card`): the rail's steps with their labels,
//! where things stand, the branch and the request's link. The shell reads
//! it from the column whenever the column changes, as it does the header's
//! buttons.

use gpui::{App, SharedString};

use super::super::CodeColumn;
use crate::data::delivery_rail::{Standing, Step, StepState};
use crate::i18n::Translate;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryDetails {
    /// The six steps, each with its label ("PR #12" for the request).
    pub steps: Vec<(Step, StepState, SharedString)>,
    pub standing: Standing,
    /// The line under the column's rail ("Pronto para mesclar").
    pub standing_text: SharedString,
    /// "1 de 2 aprovações" while the merge waits on them.
    pub approvals: Option<SharedString>,
    pub branch: Option<String>,
    /// The pull request's page, once there is one.
    pub request_url: Option<String>,
}

impl CodeColumn {
    /// Nothing without a task's checkout.
    pub fn delivery_details(&self, cx: &App) -> Option<DeliveryDetails> {
        self.root.as_ref()?;
        let rail = self.delivery_rail(self.commit_mode());
        let steps = rail
            .steps
            .iter()
            .map(|(step, state)| {
                let label: SharedString = match step {
                    Step::Request => super::rail::request_label(self).into(),
                    step => cx.t(&format!("commit.rail.steps.{}", step.key())),
                };
                (*step, *state, label)
            })
            .collect();
        let (standing_text, approvals) = super::rail::standing_text(self, &rail, cx);
        // A task worktree starts detached ("HEAD"): its branch is the task's.
        let branch = self
            .current_branch()
            .filter(|branch| branch != "HEAD")
            .or_else(|| self.task_branch());
        Some(DeliveryDetails {
            steps,
            standing: rail.standing,
            standing_text,
            approvals,
            branch,
            request_url: self.delivery.pr.as_ref().and_then(|pr| pr.url.clone()),
        })
    }
}
