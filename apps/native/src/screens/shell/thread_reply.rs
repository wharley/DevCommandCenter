//! The reply in the Slack thread a task came from (Slack as an entry, the
//! way Orca has it): when the pull request of a task asked in a thread
//! someone pasted opens — by the delivery button, the dialog or "Entregar
//! sem perguntar" — DCC asks the task's agent (the Coordinator for a task
//! of the person's) to propose the reply in that same thread with the pull
//! request's link. It waits as a card the person sends (`agent_reply`);
//! nothing goes out by itself. Only a pull request that opens while the app
//! runs: one seen open from the start was answered before, or never asked.

use std::collections::HashSet;

use dcc_core::domain::agent_guide::GUIDE_PRESET;
use dcc_core::domain::slack_thread::SlackThread;
use gpui::Context;

use super::Shell;
use crate::data::agents::AgentRecord;

/// What the shell keeps for it.
#[derive(Default)]
pub(super) struct ThreadReplies {
    /// Tasks seen without a pull request in this run.
    without: HashSet<String>,
    /// Tasks whose agent was asked.
    asked: HashSet<String>,
}

/// What the agent is told.
pub(super) fn thread_prompt(task: &str, request: &str, thread: &SlackThread) -> String {
    format!(
        "[DCC] Pull request opened: \"{task}\" — {request}.\n\nThis is DCC, not a message from the person. The task \"{task}\" came from a Slack thread someone pasted: {url} (channel_id {channel}, thread_ts {ts}). Its pull request is open now.\n\nPropose, with dcc_propose_reply on the Slack connector, the reply the person would post in that same thread (slack_send_message with channel_id \"{channel}\" and thread_ts \"{ts}\"): what was done, in a sentence or two, and the pull request's link, in the language the thread is written in. One reply, only in that thread; read the thread through the connector first if you need its words. It waits for the person's \"Enviar\". Do not open a task, do not pass this on and do not review the pull request yourself.",
        url = thread.url,
        channel = thread.channel,
        ts = thread.ts,
    )
}

impl Shell {
    /// The sidebar's rows changed: a task whose pull request just opened,
    /// asked in a Slack thread, gets its reply proposed there.
    pub(super) fn reply_in_threads(&mut self, cx: &mut Context<Self>) {
        if cfg!(test) {
            return;
        }
        let opened: Vec<(String, String, String)> = {
            let sidebar = self.sidebar.read(cx);
            let mut opened = Vec::new();
            for task in sidebar.tasks() {
                match sidebar.request_of(&task.id) {
                    None if sidebar.request_read(&task.id) => {
                        self.thread_replies.without.insert(task.id.clone());
                    }
                    Some((number, url))
                        if self.thread_replies.without.remove(&task.id)
                            && self.thread_replies.asked.insert(task.id.clone()) =>
                    {
                        let request = url.unwrap_or_else(|| format!("#{number}"));
                        opened.push((task.id.clone(), task.name.clone(), request));
                    }
                    _ => {}
                }
            }
            opened
        };
        for (task_id, name, request) in opened {
            let agent = self.thread_agent(&task_id, cx);
            cx.spawn(async move |shell, cx| {
                let read = {
                    let task_id = task_id.clone();
                    cx.background_executor()
                        .spawn(async move { crate::data::task_origin::read_task(&task_id) })
                        .await
                };
                let Some(thread) = read.ok().flatten().and_then(|read| read.thread) else {
                    return;
                };
                let Some(agent) = agent else {
                    return;
                };
                let _ = shell.update(cx, |shell, cx| {
                    shell.tell_agent(&agent, thread_prompt(&name, &request, &thread), cx)
                });
            })
            .detach();
        }
    }

    /// Who proposes the reply: the task's agent, else the Coordinator.
    fn thread_agent(&self, task_id: &str, cx: &gpui::App) -> Option<AgentRecord> {
        let sidebar = self.sidebar.read(cx);
        sidebar.task_agent(task_id).cloned().or_else(|| {
            sidebar
                .agents()
                .iter()
                .find(|agent| agent.preset.as_deref() == Some(GUIDE_PRESET))
                .cloned()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_is_told_the_exact_thread() {
        let thread = dcc_core::domain::slack_thread::slack_thread(
            "https://acme.slack.com/archives/C0ALF3UJTD4/p1795111864779439",
        )
        .unwrap();
        let prompt = thread_prompt("Cupom NATAL10", "https://github.com/a/b/pull/215", &thread);
        assert!(prompt.contains("channel_id \"C0ALF3UJTD4\""));
        assert!(prompt.contains("thread_ts \"1795111864.779439\""));
        assert!(prompt.contains("dcc_propose_reply"));
        assert!(prompt.contains("pull/215"));
    }
}
