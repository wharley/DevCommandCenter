//! "Passar para um agente…" from a task's "…" menu in the sidebar (Orca's
//! "Hand to bot…"): the task opens and, once it is read, the agent is
//! called in it as from anywhere else (`call_agent`). Opening another task
//! first drops the pass.

use gpui::Context;

use super::ConversationView;

impl ConversationView {
    pub(crate) fn hand_to(&mut self, task_id: &str, agent_id: String, cx: &mut Context<Self>) {
        self.hand = Some((task_id.to_string(), agent_id));
        self.run_hand(cx);
    }

    /// The pass waiting for its task to be read, if it is now.
    pub(super) fn run_hand(&mut self, cx: &mut Context<Self>) {
        let Some((task, _)) = &self.hand else {
            return;
        };
        if self.task_id.as_deref() != Some(task.as_str()) {
            self.hand = None;
            return;
        }
        if self.data().is_none_or(|data| &data.task_id != task) {
            return;
        }
        if let Some((_, agent)) = self.hand.take() {
            self.call_agent(agent, cx);
        }
    }
}
