//! The text of a one-shot read-only turn (the PR reviewer, the conflict
//! agent). The provider's event channel is a bounded broadcast that skips
//! what a slow reader missed, so a long answer streamed as many small deltas
//! can arrive with holes. Each finished message's own text wins over its
//! deltas, and a final answer wins over everything; the deltas are only the
//! fallback for a provider that sends no finished text.

use dcc_core::domain::provider::ProviderEvent;
use dcc_core::domain::session::AssistantMessagePhase;

#[derive(Default)]
pub(crate) struct EphemeralReply {
    deltas: String,
    completed: String,
    final_answer: Option<String>,
}

impl EphemeralReply {
    pub(crate) fn push(&mut self, event: &ProviderEvent) {
        match event {
            ProviderEvent::TextDelta { content }
            | ProviderEvent::AssistantMessageDelta { content, .. } => {
                self.deltas.push_str(content);
            }
            ProviderEvent::AssistantMessageCompleted {
                phase: AssistantMessagePhase::FinalAnswer,
                content: Some(content),
                ..
            } => self.final_answer = Some(content.clone()),
            ProviderEvent::AssistantMessageCompleted {
                content: Some(content),
                ..
            } => self.completed.push_str(content),
            _ => {}
        }
    }

    pub(crate) fn text(self) -> String {
        match self.final_answer {
            Some(answer) => answer,
            None if !self.completed.trim().is_empty() => self.completed,
            None => self.deltas,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delta(text: &str) -> ProviderEvent {
        ProviderEvent::AssistantMessageDelta {
            id: "m".into(),
            content: text.into(),
        }
    }

    fn completed(phase: AssistantMessagePhase, text: &str) -> ProviderEvent {
        ProviderEvent::AssistantMessageCompleted {
            id: "m".into(),
            phase,
            content: Some(text.into()),
            model: None,
            at: String::new(),
        }
    }

    #[test]
    fn a_finished_message_wins_over_deltas_with_holes() {
        let mut reply = EphemeralReply::default();
        // A lagging reader lost the middle of the stream.
        for event in [
            delta("Checking."),
            completed(AssistantMessagePhase::Unknown, "Checking."),
            delta("{\"verdict\":"),
            delta("}"),
            completed(AssistantMessagePhase::Unknown, "{\"verdict\":\"approve\"}"),
        ] {
            reply.push(&event);
        }
        assert_eq!(reply.text(), "Checking.{\"verdict\":\"approve\"}");
    }

    #[test]
    fn a_final_answer_wins_and_deltas_are_the_fallback() {
        let mut reply = EphemeralReply::default();
        reply.push(&completed(
            AssistantMessagePhase::Unknown,
            "thinking out loud",
        ));
        reply.push(&completed(AssistantMessagePhase::FinalAnswer, "{}"));
        assert_eq!(reply.text(), "{}");
        let mut reply = EphemeralReply::default();
        reply.push(&ProviderEvent::TextDelta {
            content: "plain".into(),
        });
        reply.push(&delta(" text"));
        assert_eq!(reply.text(), "plain text");
    }
}
