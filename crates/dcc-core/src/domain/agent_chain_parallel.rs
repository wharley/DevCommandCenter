//! Parts passed together (Synara's parallel tasks): when the parts of a
//! request do not need each other, the Coordinator ends its answer with one
//! @ line per teammate and DCC passes them all at once. Each pass names the
//! ones that went with it; the return waits for the last of them and brings
//! every answer back in one message, so the person gets one recap. A part
//! that stopped comes back as stopped, never as done.

use super::team_room::{handoff, Teammate};

/// The most parts passed from one answer.
pub const MAX_PARALLEL_PASSES: usize = 4;
const TOGETHER_LINE: &str = "Passed together with: ";

/// The teammates an answer passes to: the @ lines that close it, one per
/// teammate, in the order written, at most `MAX_PARALLEL_PASSES`; else the
/// one @ line `handoff` finds.
pub fn handoffs<'a>(answer: &str, team: &[Teammate<'a>], author: &str) -> Vec<(Teammate<'a>, String)> {
    let closing: Vec<&str> = answer
        .lines()
        .rev()
        .map(str::trim)
        .skip_while(|line| line.is_empty())
        .take_while(|line| line.is_empty() || line.trim_start_matches(['-', '*', '>', ' ']).starts_with('@'))
        .filter(|line| !line.is_empty())
        .collect();
    let mut passes: Vec<(Teammate<'a>, String)> = Vec::new();
    for line in closing.into_iter().rev() {
        let Some((mate, request)) = handoff(line, team, author) else {
            continue;
        };
        if passes.iter().all(|(known, _)| known.id != mate.id) {
            passes.push((mate, request));
        }
    }
    if passes.len() > 1 {
        passes.truncate(MAX_PARALLEL_PASSES);
        return passes;
    }
    handoff(answer, team, author).into_iter().collect()
}

/// The line a pass carries naming the others passed with it.
pub fn together_line(others: &[&str]) -> String {
    if others.is_empty() {
        return String::new();
    }
    format!("\n{TOGETHER_LINE}{}", others.join("; "))
}

/// Who `prompt` was passed together with, by name.
pub fn passed_together(prompt: &str) -> Vec<String> {
    prompt
        .lines()
        .find_map(|line| line.strip_prefix(TOGETHER_LINE))
        .map(|names| {
            names
                .split(';')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// How a part passed together ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PartEnd {
    /// Its last turn finished and nothing of it still works.
    Answered(String),
    /// It was stopped before it finished.
    Stopped,
    /// The person wrote to it since: it is theirs now.
    TakenOver,
}

/// The answers of the parts, in one message for who passed them.
pub fn together_answer(parts: &[(String, PartEnd)]) -> String {
    let mut text = String::from("They worked in parallel. What each one answered:");
    for (name, end) in parts {
        let said = match end {
            PartEnd::Answered(answer) => answer.trim().to_string(),
            PartEnd::Stopped => "(stopped before finishing: not done)".to_string(),
            PartEnd::TakenOver => "(the person took it over in that conversation)".to_string(),
        };
        text.push_str(&format!("\n\n— {}:\n{said}", name.trim()));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn team() -> Vec<Teammate<'static>> {
        ["Backend", "Frontend", "Mobile", "Docs", "Dados"]
            .into_iter()
            .map(|name| Teammate {
                id: name,
                name,
                preset: None,
            })
            .collect()
    }

    #[test]
    fn the_closing_at_lines_are_passed_together_in_order() {
        let team = team();
        let answer = "São três partes independentes.\n\n@Backend cupom na API\n@Frontend campo no checkout\n- @Mobile campo no app\n";
        let passes = handoffs(answer, &team, "coord");
        let names: Vec<&str> = passes.iter().map(|(mate, _)| mate.name).collect();
        assert_eq!(names, ["Backend", "Frontend", "Mobile"]);
        assert!(passes[2].1.starts_with("@Mobile"));
        // One line: as before.
        let one = handoffs("Backend pega.\n@Backend cupom", &team, "coord");
        assert_eq!(one.len(), 1);
        // A teammate named twice goes once; at most four go.
        let twice = handoffs("x\n@Backend a\n@Backend b\n@Frontend c", &team, "coord");
        assert_eq!(twice.len(), 2);
        let five = handoffs("x\n@Backend a\n@Frontend b\n@Mobile c\n@Docs d\n@Dados e", &team, "coord");
        assert_eq!(five.len(), MAX_PARALLEL_PASSES);
        // An @ mention in the middle of the text is not a pass of its own.
        let mid = handoffs("Falei com @Frontend ontem.\n\n@Backend cupom", &team, "coord");
        assert_eq!(mid.len(), 1);
        assert_eq!(mid[0].0.name, "Backend");
        // Never to oneself.
        assert!(handoffs("x\n@Backend a", &team, "Backend").is_empty());
    }

    #[test]
    fn a_pass_names_who_went_with_it_and_they_come_back_in_one_message() {
        let line = together_line(&["Frontend", "Mobile"]);
        assert_eq!(passed_together(&format!("↪ C → B: x{line}\n\nmore")), ["Frontend", "Mobile"]);
        assert_eq!(together_line(&[]), "");
        assert!(passed_together("↪ C → B: x").is_empty());
        let back = together_answer(&[
            ("Backend".into(), PartEnd::Answered("API pronta.".into())),
            ("Frontend".into(), PartEnd::Stopped),
            ("Mobile".into(), PartEnd::TakenOver),
        ]);
        assert!(back.contains("— Backend:\nAPI pronta."));
        // Stopped is never told as done.
        assert!(back.contains("— Frontend:\n(stopped before finishing: not done)"));
        assert!(back.contains("took it over"));
    }
}
