//! A message to an agent that lives on a paired machine: the machine
//! delivers it as it does a phone's (`mobile_room_send`, named by `agentId`),
//! on the agent's own provider, account and model there, starting its
//! conversation the first time and queueing it behind a turn at work.
//! Nothing is kept here to send later.

use dcc_core::domain::team_room::RouteReason;
use gpui::Context;
use serde_json::json;

use super::room::{Pending, TeamRoom};
use super::room_queue::Queued;
use crate::data::agent_place::own;
use crate::data::agents::AgentRecord;
use crate::i18n::Translate;
use crate::ui::Toaster;

const MESSAGES: &str = "/api/v1/mobile/room/messages";
const HANDOFF: &str = "/api/v1/mobile/room/handoff";

/// Whether the machine's line is the message `sent` from here: the same
/// words, its files' folders aside (they are at another place there).
pub(super) fn same_message(sent: &str, line: &str) -> bool {
    if !sent.contains("@/") {
        return sent == line;
    }
    let start = |text: &str| text.split("@/").next().unwrap_or_default().to_string();
    start(sent) == start(line) && sent.matches("@/").count() == line.matches("@/").count()
}

impl TeamRoom {
    pub(super) fn deliver_on_machine(
        &mut self,
        agent: AgentRecord,
        text: String,
        reason: Option<RouteReason>,
        cx: &mut Context<Self>,
    ) -> bool {
        let body = json!({ "text": text, "agentId": own(&agent.id) });
        self.post_on_machine((MESSAGES, body), agent, text, reason, cx)
    }

    /// "Passar a vez" there: the machine passes the answer `key` itself, once
    /// (`room_handoffs`), with the same message `text`.
    pub(super) fn pass_on_machine(
        &mut self,
        to: AgentRecord,
        text: String,
        key: String,
        cx: &mut Context<Self>,
    ) -> bool {
        let body = json!({ "key": key, "action": "pass" });
        self.post_on_machine((HANDOFF, body), to, text, None, cx)
    }

    fn post_on_machine(
        &mut self,
        (path, body): (&'static str, serde_json::Value),
        agent: AgentRecord,
        text: String,
        reason: Option<RouteReason>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(api) = self.api.clone() else {
            Toaster::error(cx.t("native.desktopClosed"), cx);
            return false;
        };
        let queued = super::conversation::room_session(&agent)
            .map(|session| session.session_id.clone())
            .filter(|session| self.queues_for(&agent.id, session, cx))
            .map(|session_id| Queued {
                session_id,
                id: None,
            });
        if let Some(reason) = reason {
            self.reasons
                .insert((agent.id.clone(), text.clone()), reason);
        }
        // By the machine's clock: after the last line it has (`take`).
        let at = self
            .feeds
            .iter()
            .filter(|feed| feed.agent_id == agent.id)
            .flat_map(|feed| &feed.lines)
            .map(|line| line.at.clone())
            .max()
            .unwrap_or_default();
        self.pending.push(Pending {
            agent_id: agent.id.clone(),
            text: text.clone(),
            at,
            queued,
        });
        self.sending = true;
        self.list.follow();
        cx.notify();
        let machine = self.place.clone();
        cx.spawn(async move |this, cx| {
            let sent = cx
                .background_executor()
                .spawn(async move {
                    let sent = api.post(path, &body);
                    // The turn that starts shows at once, not at the list's
                    // next look.
                    if let (Ok(_), Some(machine)) = (&sent, machine) {
                        crate::data::machine_lists::read_now(&machine);
                    }
                    sent
                })
                .await;
            let _ = this.update(cx, |room, cx| {
                room.sending = false;
                match sent {
                    // It had gone already: that pass is what shows.
                    Ok(answer) if answer["alreadyPassed"] == true => {
                        room.pending.retain(|pending| pending.text != text);
                    }
                    Ok(answer) => {
                        let word = |key: &str| answer.get(key)?.as_str().map(str::to_string);
                        // What the machine did, not what was expected here.
                        let queued =
                            word("sessionId")
                                .zip(word("queuedId"))
                                .map(|(session_id, id)| Queued {
                                    session_id,
                                    id: Some(id),
                                });
                        if let Some(pending) = room
                            .pending
                            .iter_mut()
                            .rfind(|pending| pending.text == text)
                        {
                            pending.queued = queued;
                        }
                        if !cfg!(test) {
                            room.sidebar
                                .update(cx, |sidebar, cx| sidebar.reload_now(cx));
                        }
                    }
                    Err(error) => {
                        room.pending.retain(|pending| pending.text != text);
                        Toaster::error(error.to_string(), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        true
    }

    /// "Tentar de novo" there: the same prompt to the same conversation.
    pub(super) fn retry_on_machine(
        &mut self,
        session_id: String,
        turn_id: String,
        prompt: String,
        cx: &mut Context<Self>,
    ) {
        let Some(api) = self.api.clone() else {
            Toaster::error(cx.t("native.desktopClosed"), cx);
            return;
        };
        if !self.live.retried.insert(turn_id.clone()) {
            return;
        }
        self.list.follow();
        cx.notify();
        let body = json!({ "text": prompt, "sessionId": session_id, "retryOf": turn_id });
        cx.spawn(async move |this, cx| {
            let sent = cx
                .background_executor()
                .spawn(async move { api.post(MESSAGES, &body) })
                .await;
            let _ = this.update(cx, |room, cx| {
                if let Err(error) = sent {
                    room.live.retried.remove(&turn_id);
                    Toaster::error(error.to_string(), cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::same_message;

    #[test]
    fn a_file_is_the_same_message_wherever_the_machine_put_it() {
        assert!(same_message("oi", "oi"));
        assert!(!same_message("oi", "oi de novo"));
        assert!(same_message(
            "veja @/Users/me/tela 1.png",
            "veja @/home/dcc/.dcc/uploads/x/tela 1.png"
        ));
        assert!(!same_message("veja @/Users/me/a.png", "veja isto"));
    }
}
