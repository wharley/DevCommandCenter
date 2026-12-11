//! Quick answers to the question on the field (Orca's): the agent's
//! recommended option marked with ★, the keys 1–n pick an option and Enter
//! sends — the recommended one when nothing is picked. The keys only count
//! while the field is empty, so they never take what the person types.
//!
//! The recommended option is the one whose label says so ("(Recommended)",
//! as the providers' ask tools write it), else the first: the tools ask
//! the model to put it there.

use dcc_core::ports::provider::ProviderUserInputOption;
use gpui::{Context, KeyDownEvent, Window};

use super::room::TeamRoom;
use super::room_question_steps::Pick;

/// The marks the providers add to a recommended option's label.
const MARKS: [&str; 4] = [
    "(recommended)",
    "(recomendado)",
    "(recomendada)",
    "(recomendação)",
];

/// The mark's place in `label` and its length there, ignoring case.
fn mark_at(label: &str) -> Option<(usize, usize)> {
    label.char_indices().find_map(|(at, _)| {
        MARKS.iter().find_map(|mark| {
            let rest = &label[at..];
            let end = rest
                .char_indices()
                .nth(mark.chars().count())
                .map_or(rest.len(), |(end, _)| end);
            (rest[..end].to_lowercase() == *mark).then_some((at, end))
        })
    })
}

/// Which of `options` is recommended.
pub(super) fn recommended(options: &[ProviderUserInputOption]) -> Option<usize> {
    if options.is_empty() {
        return None;
    }
    Some(
        options
            .iter()
            .position(|option| mark_at(&option.label).is_some())
            .unwrap_or(0),
    )
}

/// The label as shown, its mark left out (the ★ says it).
pub(super) fn shown_label(label: &str) -> String {
    match mark_at(label) {
        Some((at, len)) => format!("{}{}", &label[..at], &label[at + len..])
            .trim()
            .to_string(),
        None => label.to_string(),
    }
}

/// The option a digit key picks, 1-based.
fn digit(key: &str) -> Option<usize> {
    let number: usize = key.parse().ok()?;
    (1..=9).contains(&number).then(|| number - 1)
}

impl TeamRoom {
    /// A key while the field is empty and a question waits: a digit picks
    /// that option, Enter sends (or moves on), the recommended one when the
    /// step has no answer yet.
    pub(super) fn question_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        if modifiers.platform || modifiers.control || modifiers.alt || modifiers.shift {
            return;
        }
        if !self.input.read(cx).text().trim().is_empty() {
            return;
        }
        let agents = self.list.model().agents.clone();
        let Some(question) = self.questions(&agents).into_iter().next() else {
            return;
        };
        let request = question.request.request_id.clone();
        if self.questions.sending.contains(&request) {
            return;
        }
        let draft = self.questions.draft(&question);
        let total = draft.total();
        let step = draft.step.min(total.saturating_sub(1));
        let reviewing = draft.reviewing();
        let Some(asked) = question.request.questions.get(step) else {
            return;
        };
        if let Some(index) = digit(&keystroke.key) {
            let Some(option) = asked.options.get(index).filter(|_| !reviewing) else {
                return;
            };
            cx.stop_propagation();
            self.pick_answer(
                &question,
                step,
                Pick::Option(option.label.clone()),
                window,
                cx,
            );
            return;
        }
        if keystroke.key != "enter" {
            return;
        }
        cx.stop_propagation();
        let unanswered = !reviewing
            && draft
                .answer(step, &self.questions.other_text(&request, step, cx))
                .is_none();
        if unanswered {
            let Some(index) = recommended(&asked.options) else {
                return;
            };
            let label = asked.options[index].label.clone();
            self.pick_answer(&question, step, Pick::Option(label), window, cx);
        }
        if reviewing || total == 1 {
            self.send_question(&question, cx);
        } else {
            self.step_question(&question, true, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn option(label: &str) -> ProviderUserInputOption {
        ProviderUserInputOption {
            label: label.into(),
            description: String::new(),
        }
    }

    #[test]
    fn the_marked_option_is_recommended_else_the_first() {
        let marked = [option("Só Chrome"), option("Chrome e Safari (Recommended)")];
        assert_eq!(recommended(&marked), Some(1));
        assert_eq!(recommended(&[option("A"), option("B")]), Some(0));
        assert_eq!(recommended(&[]), None);
        assert_eq!(
            shown_label("Chrome e Safari (Recommended)"),
            "Chrome e Safari"
        );
        assert_eq!(shown_label("Sim (recomendado)"), "Sim");
        assert_eq!(shown_label("Só Chrome"), "Só Chrome");
    }

    #[test]
    fn digits_one_to_nine_pick() {
        assert_eq!(digit("1"), Some(0));
        assert_eq!(digit("9"), Some(8));
        assert_eq!(digit("0"), None);
        assert_eq!(digit("a"), None);
    }
}
