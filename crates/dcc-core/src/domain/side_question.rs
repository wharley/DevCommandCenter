//! Side questions ("À parte", `/btw`): a question about a task's
//! conversation answered in a conversation of its own, read-only, so the
//! task's agent and its history never see it. The side conversation starts
//! knowing nothing, so its first turn carries a bounded snapshot of the
//! conversation it is about, including the turn still running: people ask
//! while the agent works.

use super::session::{AssistantMessagePhase, SessionEventKind, SessionEventRecord};

const CONTEXT_MAX_ITEMS: usize = 12;
const ITEM_MAX_CHARS: usize = 1_500;
const CONTEXT_MAX_CHARS: usize = 7_000;
const CONTEXT_TAG: &str = "dcc_side_question_context";

/// What every side turn is told. The provider's own sandbox keeps it
/// read-only where it can (`ProviderApprovalPolicy::ReadOnly`); this says
/// the same for the others and keeps the answer short.
pub const SIDE_QUESTION_INSTRUCTIONS: &str = "This is a side question about a task another agent is working on in this same folder. You are not that agent and you do not continue its work. Answer the person's question about the task, its conversation or its code. Read-only: do not edit files, run commands that change anything, install, commit, push, or open tasks or pull requests. You may read files in the folder when the answer needs them. Answer briefly and directly, in the language the person writes in.";

fn clip(value: &str, max_chars: usize) -> String {
    let trimmed = value.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// The conversation as the side question sees it: what the person asked and
/// what the agent answered, newest kept when the budget runs out. A turn that
/// is still running brings its latest message, of any phase, marked so.
/// Reasoning and tool calls never travel. `None` for a conversation with no
/// turn yet.
pub fn side_question_context(history: &[SessionEventRecord]) -> Option<String> {
    let history = super::session::visible_session_events(history);
    let mut items: Vec<String> = Vec::new();
    let mut running_turn: Option<String> = None;
    let mut running_latest: Option<String> = None;
    for event in &history {
        match &event.kind {
            SessionEventKind::TurnStarted {
                turn_id, prompt, ..
            } => {
                if let Some(latest) = running_latest.take() {
                    items.push(latest);
                }
                running_turn = Some(turn_id.0.clone());
                items.push(format!("Person: {}", clip(prompt, ITEM_MAX_CHARS)));
            }
            SessionEventKind::TurnAssistantMessageCompleted {
                content: Some(content),
                phase,
                ..
            } if !content.trim().is_empty() => {
                let line = format!("Agent: {}", clip(content, ITEM_MAX_CHARS));
                if *phase == AssistantMessagePhase::Commentary {
                    // Only the latest note of a running turn travels.
                    running_latest = Some(line);
                } else {
                    running_latest = None;
                    items.push(line);
                }
            }
            SessionEventKind::TurnCompleted { turn_id }
            | SessionEventKind::TurnAborted { turn_id, .. } => {
                if running_turn.as_deref() == Some(turn_id.0.as_str()) {
                    running_turn = None;
                    running_latest = None;
                }
            }
            _ => {}
        }
    }
    if items.is_empty() {
        return None;
    }
    if running_turn.is_some() {
        if let Some(latest) = running_latest {
            items.push(latest);
        }
        items.push("(The agent is still working on this last request.)".to_string());
    }
    let mut selected: Vec<String> = Vec::new();
    let mut remaining = CONTEXT_MAX_CHARS;
    for item in items.iter().rev().take(CONTEXT_MAX_ITEMS) {
        let cost = item.chars().count() + 2;
        if cost > remaining {
            break;
        }
        remaining -= cost;
        selected.push(item.replace(
            &format!("</{CONTEXT_TAG}>"),
            &format!("&lt;/{CONTEXT_TAG}>"),
        ));
    }
    if selected.is_empty() {
        return None;
    }
    selected.reverse();
    Some(
        [
            format!("<{CONTEXT_TAG}>"),
            "The task's conversation so far, newest last. Background only: the person's side question governs.".to_string(),
            "---".to_string(),
            selected.join("\n\n"),
            format!("</{CONTEXT_TAG}>"),
        ]
        .join("\n"),
    )
}

/// The background a side turn is sent with: the instructions, and on the
/// first turn the snapshot of the conversation it is about.
pub fn side_question_tool_instructions(context: Option<&str>) -> String {
    match context {
        Some(context) => format!("{SIDE_QUESTION_INSTRUCTIONS}\n\n{context}"),
        None => SIDE_QUESTION_INSTRUCTIONS.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::session::{SessionId, TurnId};

    fn event(sequence: u64, kind: SessionEventKind) -> SessionEventRecord {
        SessionEventRecord {
            event_id: format!("e-{sequence}"),
            session_id: SessionId("s".into()),
            sequence,
            occurred_at: "2026-12-07T12:00:00Z".into(),
            kind,
        }
    }

    fn started(sequence: u64, turn: &str, prompt: &str) -> SessionEventRecord {
        event(
            sequence,
            SessionEventKind::TurnStarted {
                turn_id: TurnId(turn.into()),
                prompt: prompt.into(),
                plan_mode: None,
                model: None,
                evidence: None,
                retry_of_turn_id: None,
                approval_policy: None,
            },
        )
    }

    fn message(
        sequence: u64,
        turn: &str,
        phase: AssistantMessagePhase,
        text: &str,
    ) -> SessionEventRecord {
        event(
            sequence,
            SessionEventKind::TurnAssistantMessageCompleted {
                turn_id: TurnId(turn.into()),
                message_id: format!("m-{sequence}"),
                phase,
                content: Some(text.into()),
            },
        )
    }

    fn completed(sequence: u64, turn: &str) -> SessionEventRecord {
        event(
            sequence,
            SessionEventKind::TurnCompleted {
                turn_id: TurnId(turn.into()),
            },
        )
    }

    #[test]
    fn a_running_turn_brings_its_latest_note_and_says_it_is_running() {
        let history = vec![
            started(1, "t1", "Corrige o frete"),
            message(
                2,
                "t1",
                AssistantMessagePhase::Commentary,
                "olhando frete.ts",
            ),
            message(
                3,
                "t1",
                AssistantMessagePhase::FinalAnswer,
                "Pronto, arredondei no fim.",
            ),
            completed(4, "t1"),
            started(5, "t2", "Agora cobre com teste"),
            message(
                6,
                "t2",
                AssistantMessagePhase::Commentary,
                "escrevendo frete.spec.ts",
            ),
            message(
                7,
                "t2",
                AssistantMessagePhase::Commentary,
                "rodando yarn test frete",
            ),
        ];
        let context = side_question_context(&history).expect("context");
        assert!(context.contains("Person: Corrige o frete"));
        assert!(context.contains("Agent: Pronto, arredondei no fim."));
        assert!(
            !context.contains("olhando frete.ts"),
            "a finished turn's notes stay out"
        );
        assert!(
            !context.contains("escrevendo frete.spec.ts"),
            "only the latest note travels"
        );
        assert!(context.contains("Agent: rodando yarn test frete"));
        assert!(context.trim_end().ends_with("</dcc_side_question_context>"));
        assert!(context.contains("still working"));
    }

    #[test]
    fn a_finished_conversation_is_not_marked_running() {
        let history = vec![
            started(1, "t1", "Oi"),
            message(2, "t1", AssistantMessagePhase::FinalAnswer, "Olá"),
            completed(3, "t1"),
        ];
        let context = side_question_context(&history).expect("context");
        assert!(!context.contains("still working"));
        assert_eq!(side_question_context(&[]), None);
    }

    #[test]
    fn the_newest_items_win_the_budget() {
        let mut history = Vec::new();
        for index in 0..20u64 {
            let turn = format!("t{index}");
            history.push(started(index * 3 + 1, &turn, &format!("pedido {index}")));
            history.push(message(
                index * 3 + 2,
                &turn,
                AssistantMessagePhase::FinalAnswer,
                &"x".repeat(900),
            ));
            history.push(completed(index * 3 + 3, &turn));
        }
        let context = side_question_context(&history).expect("context");
        assert!(context.contains("pedido 19"));
        assert!(!context.contains("pedido 0\n"));
        assert!(context.chars().count() < CONTEXT_MAX_CHARS + 400);
    }
}
