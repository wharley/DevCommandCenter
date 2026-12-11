//! The face of the agent the open task belongs to (Compozy): on the
//! stage's Chat tab and at the end of the conversation's origin line
//! ("trabalhando:"). The sidebar knows whose task it is
//! (`data::task_agents`); this follows the open task and the team.

use gpui::Context;

use super::Shell;
use crate::screens::conversation::origin::WorkingAgent;

impl Shell {
    pub(super) fn sync_task_face(&mut self, cx: &mut Context<Self>) {
        let task = self.conversation.read(cx).task_id().map(str::to_string);
        let agent = task
            .as_deref()
            .and_then(|task| self.sidebar.read(cx).task_agent(task))
            .map(|agent| WorkingAgent {
                name: agent.name.clone(),
                avatar: agent.avatar.clone(),
            });
        let face = agent.as_ref().map(|agent| agent.avatar.clone());
        self.stage
            .update(cx, |stage, cx| stage.set_chat_agent(face, cx));
        self.conversation.update(cx, |conversation, cx| {
            conversation.set_working_agent(agent, cx)
        });
    }
}
