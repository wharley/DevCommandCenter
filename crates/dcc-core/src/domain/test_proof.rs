//! A test's result on the task's pull request: what the person chose to
//! take there, what became of it, and the comment itself. DCC writes the
//! comment from the record, with no model; what the agent or a page said is
//! put in as plain text, so it names nobody, links nothing and draws
//! nothing on its own.

use serde::{Deserialize, Serialize};
use specta::Type;

use super::test_run::{TestFlowStatus, TestRun, TestRunPhase};

/// What tells DCC's own comments from everyone else's. Never shown.
pub const PROOF_MARK: &str = "<!-- dcc-test-proof -->";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum TestVideoState {
    /// Nothing recorded it: not this computer's Browser.
    #[default]
    None,
    Kept,
    /// It should have been recorded and was not.
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct TestVideo {
    pub state: TestVideoState,
    pub seconds: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum TestProofState {
    #[default]
    None,
    /// The person chose to take it; there is no pull request yet.
    Waiting,
    Sent,
    /// It did not go; `error` says why, in the forge's words.
    Failed,
    /// This computer's GitHub CLI sends no files yet.
    OldCli,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ProofLanguage {
    #[default]
    Pt,
    En,
}

/// What of a test goes along with its text.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct ProofPick {
    /// The pictures, by number.
    pub shots: Vec<u32>,
    pub video: bool,
    pub language: ProofLanguage,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct TestProof {
    pub state: TestProofState,
    /// The pull request it went to.
    pub number: u32,
    /// The comment.
    pub url: String,
    pub error: String,
    pub pick: ProofPick,
}

/// The files a comment refers to, by the names they have beside it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProofFiles {
    pub shots: Vec<String>,
    pub video: Option<String>,
}

impl TestRun {
    /// Whether this result can be taken to a pull request.
    pub fn can_prove(&self) -> bool {
        matches!(self.phase, TestRunPhase::Passed | TestRunPhase::Failed)
            && !self.outdated
            && self.proof.state != TestProofState::Sent
    }

    /// Everything the test kept.
    pub fn whole(&self, language: ProofLanguage) -> ProofPick {
        ProofPick {
            shots: (1..=self.shots).collect(),
            video: self.video.state == TestVideoState::Kept,
            language,
        }
    }
}

/// Text as it is: no Markdown, HTML, mention, reference or link of its own.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut before = ' ';
    for one in text.split_whitespace().collect::<Vec<_>>().join(" ").chars() {
        match one {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\\' | '`' | '*' | '_' | '[' | ']' | '(' | ')' | '!' | '|' | '~' | '$' => {
                out.push('\\');
                out.push(one);
            }
            // GitHub looks for these after it drew the text: only a break
            // that nobody sees keeps them from being found.
            '@' | '#' => {
                out.push(one);
                out.push('\u{200b}');
            }
            ':' => {
                out.push(':');
                if before.is_alphabetic() {
                    out.push('\u{200b}');
                }
            }
            '.' if before.is_alphanumeric() && out.to_lowercase().ends_with("www") => {
                out.push_str("\u{200b}.");
            }
            _ if one.is_control() => {}
            _ => out.push(one),
        }
        before = one;
    }
    out
}

struct Words {
    title: &'static str,
    passed: &'static str,
    failed: &'static str,
    head: &'static str,
    blocked: &'static str,
    not_tested: &'static str,
    picture: &'static str,
    browser: &'static str,
    by: &'static str,
    cuts: &'static str,
    local: &'static str,
}

const PT: Words = Words {
    title: "Testado como uma pessoa",
    passed: "Passou",
    failed: "Falhou",
    head: "| Fluxo | Resultado | O que apareceu |",
    blocked: "Não testado",
    not_tested: "Não testado",
    picture: "Captura",
    browser: "Navegador",
    by: "Teste feito pelo agente no Dev Command Center.",
    cuts: "O vídeo pula as pausas.",
    local: " com mudanças locais",
};

const EN: Words = Words {
    title: "Tested as a person would",
    passed: "Passed",
    failed: "Failed",
    head: "| Flow | Result | What showed |",
    blocked: "Not tested",
    not_tested: "Not tested",
    picture: "Screenshot",
    browser: "Browser",
    by: "Tested by the agent in Dev Command Center.",
    cuts: "The video skips the pauses.",
    local: " with local changes",
};

/// The comment, in Markdown, with its files as `./name`.
pub fn proof_text(run: &TestRun, files: &ProofFiles, language: ProofLanguage) -> String {
    let words = match language {
        ProofLanguage::Pt => PT,
        ProofLanguage::En => EN,
    };
    let (sign, result) = if run.phase == TestRunPhase::Passed {
        ("✅", words.passed)
    } else {
        ("❌", words.failed)
    };
    let commit: String = run
        .commit
        .chars()
        .filter(char::is_ascii_hexdigit)
        .take(7)
        .collect();
    let mut place = Vec::new();
    if !run.environment.is_empty() {
        place.push(plain(&run.environment));
    }
    if !commit.is_empty() {
        let more = if run.local_changes { words.local } else { "" };
        place.push(format!("commit `{commit}`{more}"));
    }
    let mut parts = vec![
        PROOF_MARK.to_string(),
        format!("### {sign} {}: {}", words.title, result.to_lowercase()),
    ];
    if !place.is_empty() {
        parts.push(place.join(", "));
    }
    let rows = run.flows.iter().map(|flow| {
        let result = match flow.status {
            TestFlowStatus::Passed => format!("✅ {}", words.passed),
            TestFlowStatus::Failed => format!("❌ {}", words.failed),
            _ => format!("➖ {}", words.blocked),
        };
        format!("| {} | {result} | {} |", plain(&flow.name), plain(&flow.note))
    });
    parts.push(
        [words.head.to_string(), "|---|---|---|".to_string()]
            .into_iter()
            .chain(rows)
            .collect::<Vec<_>>()
            .join("\n"),
    );
    if !run.not_tested.is_empty() {
        let items: Vec<String> = run
            .not_tested
            .iter()
            .map(|item| plain(item.trim_end_matches('.')))
            .collect();
        parts.push(format!("**{}:** {}.", words.not_tested, items.join("; ")));
    }
    if let Some(video) = &files.video {
        // Alone in its paragraph it becomes a player.
        parts.push(format!("![](./{video})"));
    }
    if !files.shots.is_empty() {
        let cells: Vec<String> = files
            .shots
            .iter()
            .enumerate()
            .map(|(at, file)| format!("![{} {}](./{file})", words.picture, at + 1))
            .collect();
        parts.push(side_by_side(&cells));
    }
    let mut about = Vec::new();
    if !run.browser.is_empty() {
        about.push(format!("{}: {}.", words.browser, plain(&run.browser)));
    }
    about.push(words.by.to_string());
    if files.video.is_some() {
        about.push(words.cuts.to_string());
    }
    parts.push(format!("<sub>{}</sub>", about.join(" ")));
    parts.join("\n\n") + "\n"
}

fn side_by_side(cells: &[String]) -> String {
    if let [only] = cells {
        return only.clone();
    }
    let mut lines: Vec<String> = cells
        .chunks(2)
        .map(|pair| {
            let second = pair.get(1).map(String::as_str).unwrap_or(" ");
            format!("| {} | {second} |", pair[0])
        })
        .collect();
    lines.insert(1, "|---|---|".to_string());
    lines.join("\n")
}

/// A posted comment without the files that did not get there: `None` when
/// all of them did.
pub fn without_missing_files(text: &str) -> Option<String> {
    let mut out = String::new();
    let mut rest = text;
    let mut any = false;
    while let Some(at) = rest.find("](./") {
        let (Some(from), Some(end)) = (rest[..at].rfind("!["), rest[at..].find(')')) else {
            out.push_str(&rest[..at + 4]);
            rest = &rest[at + 4..];
            continue;
        };
        out.push_str(&rest[..from]);
        rest = &rest[at + end + 1..];
        any = true;
    }
    any.then(|| out + rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::test_run::TestRunFlow;

    fn run() -> TestRun {
        TestRun {
            phase: TestRunPhase::Passed,
            environment: "Preview".into(),
            commit: "6d6a5c1f00".into(),
            browser: "WebKit".into(),
            flows: vec![TestRunFlow {
                name: "Comprar com cartão".into(),
                status: TestFlowStatus::Passed,
                note: "Pedido em análise, total de R$ 97,01.".into(),
                ..Default::default()
            }],
            not_tested: vec!["Pix e boleto.".into()],
            shots: 3,
            ..Default::default()
        }
    }

    #[test]
    fn the_comment_says_what_was_tested_and_shows_it() {
        let files = ProofFiles {
            shots: vec!["captura-1.png".into(), "captura-2.png".into(), "captura-3.png".into()],
            video: Some("teste.mp4".into()),
        };
        let text = proof_text(&run(), &files, ProofLanguage::Pt);
        assert_eq!(
            text,
            "<!-- dcc-test-proof -->\n\n### ✅ Testado como uma pessoa: passou\n\nPreview, commit `6d6a5c1`\n\n| Fluxo | Resultado | O que apareceu |\n|---|---|---|\n| Comprar com cartão | ✅ Passou | Pedido em análise, total de R\\$ 97,01. |\n\n**Não testado:** Pix e boleto.\n\n![](./teste.mp4)\n\n| ![Captura 1](./captura-1.png) | ![Captura 2](./captura-2.png) |\n|---|---|\n| ![Captura 3](./captura-3.png) |   |\n\n<sub>Navegador: WebKit. Teste feito pelo agente no Dev Command Center. O vídeo pula as pausas.</sub>\n"
        );
        let mut failed = run();
        failed.phase = TestRunPhase::Failed;
        failed.local_changes = true;
        let text = proof_text(&failed, &ProofFiles::default(), ProofLanguage::En);
        assert!(text.contains("### ❌ Tested as a person would: failed"));
        assert!(text.contains("commit `6d6a5c1` with local changes"));
        assert!(!text.contains("]("));
    }

    #[test]
    fn what_a_page_or_an_agent_wrote_stays_text() {
        let mut one = run();
        one.flows[0].note =
            "@giovanni veja #12 em https://x.test | ![a](./b.png)\n<img src=x> www.x.test".into();
        let text = proof_text(&one, &ProofFiles::default(), ProofLanguage::Pt);
        let row = text.lines().find(|line| line.contains("giovanni")).unwrap();
        for hidden in ["@giovanni", "#12", "https://", "](", "<img", "www."] {
            assert!(!row.contains(hidden), "{hidden}: {row}");
        }
        assert_eq!(row.matches(" | ").count(), 2, "one row: {row}");
    }

    #[test]
    fn only_a_result_of_the_code_as_it_is_goes() {
        let mut one = run();
        assert!(one.can_prove());
        one.outdated = true;
        assert!(!one.can_prove());
        one.outdated = false;
        one.phase = TestRunPhase::Blocked;
        assert!(!one.can_prove());
        one.phase = TestRunPhase::Failed;
        assert!(one.can_prove());
        one.proof.state = TestProofState::Sent;
        assert!(!one.can_prove(), "it is there already");
    }

    #[test]
    fn a_file_that_did_not_arrive_leaves_no_broken_picture() {
        let posted = "a\n\n![](./teste.mp4)\n\n| ![Captura 1](https://github.com/x) | ![Captura 2](./captura-2.png) |";
        assert_eq!(
            without_missing_files(posted).unwrap(),
            "a\n\n\n\n| ![Captura 1](https://github.com/x) |  |"
        );
        assert_eq!(without_missing_files("![a](https://b)"), None);
    }
}
