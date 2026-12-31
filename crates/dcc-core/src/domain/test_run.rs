//! A test an agent did as a person would (`dcc_test_start` …
//! `dcc_test_report`): asked of the person, walked through in the Browser,
//! then reported flow by flow. The whole record goes in each session event
//! (`SessionEventKind::TestRunUpdated`), the last one wins, so the card
//! needs nothing else to be read back. "Passed" is DCC's to accept: it wants
//! the page opened and a picture taken during this test (`accept`).

use serde::{Deserialize, Serialize};
use specta::Type;

use super::test_proof::{TestProof, TestVideo};

pub const MAX_RUN_FLOWS: usize = 12;
pub const MAX_NOTE_CHARS: usize = 400;
/// The pictures one test keeps, for its card.
pub const MAX_RUN_SHOTS: usize = 8;
/// A failed test is fixed and run again at most this many times.
pub const MAX_RETRIES: u32 = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum TestRunPhase {
    /// Waiting for the person's OK.
    #[default]
    Asking,
    Running,
    /// Stopped at something only the person can do.
    NeedsPerson,
    Passed,
    Failed,
    /// It could not be tested.
    Blocked,
    Declined,
    /// Stopped by the person, or the turn ended before a report.
    Stopped,
}

impl TestRunPhase {
    pub fn is_open(self) -> bool {
        matches!(self, Self::Asking | Self::Running | Self::NeedsPerson)
    }

    /// Waiting for the person now.
    pub fn waits(self) -> bool {
        matches!(self, Self::Asking | Self::NeedsPerson)
    }
}

/// How the test account gets in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum TestSignIn {
    /// The person signs in on the page, once.
    #[default]
    Person,
    /// This computer keeps the account: DCC signs in when it is asked to.
    Ready,
    /// DCC is filling the form now.
    Filling,
    Entered,
    /// The page did not take it, or wants what only the person can do.
    Stopped,
    /// The person took the page while DCC was filling it ("Assumir").
    TakenOver,
}

/// The code the page waits for, when that is what the person has to give.
/// Never the code itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum TestCode {
    /// Something else is needed, or nothing.
    #[default]
    None,
    Asked,
    /// DCC is typing the one the person gave.
    Typing,
    /// The page did not take the last one; another may be given.
    Refused,
}

impl TestCode {
    /// Whether the person may give one now.
    pub fn is_wanted(self) -> bool {
        matches!(self, Self::Asked | Self::Refused)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum TestFlowStatus {
    #[default]
    Pending,
    Passed,
    Failed,
    /// Not tested; the note says why.
    Blocked,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum TestDeployState {
    /// The test is not on a commit's deploy.
    #[default]
    None,
    Waiting,
    Ready,
    Failed,
    /// GitHub knows no deploy of this commit there.
    Missing,
}

/// The commit's deploy a test opens.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct TestDeploy {
    pub state: TestDeployState,
    /// Seconds DCC waited for it.
    pub waited: u32,
    /// What the service says of a failed one.
    pub note: String,
    /// Where its log is.
    pub link: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct TestRunFlow {
    pub name: String,
    pub steps: u32,
    pub status: TestFlowStatus,
    /// What was seen, or why not.
    pub note: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct TestRun {
    pub id: String,
    pub phase: TestRunPhase,
    pub environment: String,
    pub url: String,
    /// What DCC runs to have the app up during the test, outside the
    /// agent's sandbox: the person sees it before agreeing.
    pub command: String,
    pub production: bool,
    /// The person let it send and pay here without asking each time.
    pub unasked: bool,
    pub deploy: TestDeploy,
    /// The test account's name, when the project has one.
    pub account: String,
    pub sign_in: TestSignIn,
    pub flows: Vec<TestRunFlow>,
    /// What was left out, in the agent's words.
    pub not_tested: Vec<String>,
    /// What the person has to do, while `NeedsPerson`.
    pub needs: String,
    /// Whether that is a code DCC types for them.
    pub code: TestCode,
    /// The page it waits on is in this machine's own browser, so the phone
    /// can show it.
    pub phone_page: bool,
    /// How many times it stopped for the person, so each one notifies.
    pub stops: u32,
    /// The commit the checkout was on.
    pub commit: String,
    /// It ran on that commit with local changes on top.
    pub local_changes: bool,
    /// The engine that opened the page: it is not every browser.
    pub browser: String,
    /// How many pictures were kept; they are read by number.
    pub shots: u32,
    /// The page as it was used, recorded by DCC.
    pub video: TestVideo,
    /// What became of this result on the pull request.
    pub proof: TestProof,
    /// 1 on the first try, more when it is run again after a fix.
    pub attempt: u32,
    pub started_at: String,
    pub ended_at: Option<String>,
    /// The code changed after this result. Worked out when it is read.
    #[serde(skip_deserializing)]
    pub outdated: bool,
}

/// What an agent says of one flow.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FlowReport {
    pub name: String,
    pub status: ReportedStatus,
    pub note: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportedStatus {
    Passed,
    Failed,
    NotTested,
}

fn same(left: &str, right: &str) -> bool {
    left.trim().to_lowercase() == right.trim().to_lowercase()
}

fn note(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= MAX_NOTE_CHARS {
        return text;
    }
    let cut: String = text.chars().take(MAX_NOTE_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

impl TestRun {
    /// Takes the agent's report, or says what is missing for it. `opened`:
    /// the test's page came up; `shots`: pictures taken during it.
    pub fn accept(
        &mut self,
        reports: &[FlowReport],
        not_tested: &[String],
        opened: bool,
        shots: u32,
    ) -> Result<(), String> {
        for report in reports {
            if !self.flows.iter().any(|flow| same(&flow.name, &report.name)) {
                return Err(format!("“{}” is not a flow of this test", report.name));
            }
            if report.note.trim().is_empty() {
                return Err(format!("say in a note what you saw in “{}”", report.name));
            }
        }
        if let Some(missing) = self
            .flows
            .iter()
            .find(|flow| !reports.iter().any(|report| same(&flow.name, &report.name)))
        {
            return Err(format!(
                "“{}” has no result; use not_tested and say why when it was not done",
                missing.name
            ));
        }
        let passed = reports
            .iter()
            .any(|report| report.status == ReportedStatus::Passed);
        if passed && !opened {
            return Err(
                "no page was opened in this test, so nothing in it can be passed".to_string(),
            );
        }
        if passed && shots == 0 {
            return Err(
                "no picture was taken in this test: take one with dcc_browser_screenshot where the result shows, then report again".to_string(),
            );
        }
        for flow in &mut self.flows {
            if let Some(report) = reports.iter().rev().find(|one| same(&one.name, &flow.name)) {
                flow.status = match report.status {
                    ReportedStatus::Passed => TestFlowStatus::Passed,
                    ReportedStatus::Failed => TestFlowStatus::Failed,
                    ReportedStatus::NotTested => TestFlowStatus::Blocked,
                };
                flow.note = note(&report.note);
            }
        }
        self.not_tested = not_tested
            .iter()
            .map(|item| note(item))
            .filter(|item| !item.is_empty())
            .collect();
        self.shots = shots;
        let any = |status| self.flows.iter().any(|flow| flow.status == status);
        self.phase = if any(TestFlowStatus::Failed) {
            TestRunPhase::Failed
        } else if any(TestFlowStatus::Blocked) || self.flows.is_empty() {
            TestRunPhase::Blocked
        } else {
            TestRunPhase::Passed
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(names: &[&str]) -> TestRun {
        TestRun {
            phase: TestRunPhase::Running,
            flows: names
                .iter()
                .map(|name| TestRunFlow {
                    name: name.to_string(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    fn report(name: &str, status: ReportedStatus) -> FlowReport {
        FlowReport {
            name: name.into(),
            status,
            note: "O pedido apareceu como pago.".into(),
        }
    }

    #[test]
    fn passed_needs_a_page_and_a_picture_of_this_test() {
        let mut one = run(&["Comprar"]);
        let good = [report("comprar", ReportedStatus::Passed)];
        assert!(one.accept(&good, &[], false, 1).is_err());
        assert!(one.accept(&good, &[], true, 0).is_err());
        assert_eq!(one.phase, TestRunPhase::Running, "nothing was taken");
        one.accept(&good, &["Boleto".into()], true, 2).unwrap();
        assert_eq!(one.phase, TestRunPhase::Passed);
        assert_eq!((one.shots, one.not_tested.len()), (2, 1));
    }

    #[test]
    fn a_flow_left_out_never_reads_as_passed() {
        let mut two = run(&["Entrar", "Comprar"]);
        let entered = report("Entrar", ReportedStatus::Passed);
        assert!(two.accept(&[entered.clone()], &[], true, 1).is_err());
        let other = report("Outro", ReportedStatus::Passed);
        assert!(two.accept(&[entered.clone(), other], &[], true, 1).is_err());
        let blocked = report("Comprar", ReportedStatus::NotTested);
        two.accept(&[entered.clone(), blocked], &[], true, 1).unwrap();
        assert_eq!(two.phase, TestRunPhase::Blocked);
        let failed = report("Comprar", ReportedStatus::Failed);
        two.accept(&[entered, failed], &[], true, 1).unwrap();
        assert_eq!(two.phase, TestRunPhase::Failed);
    }

    #[test]
    fn what_could_not_be_opened_is_reported_without_a_picture() {
        let mut one = run(&["Comprar"]);
        let silent = FlowReport {
            note: " ".into(),
            ..report("Comprar", ReportedStatus::NotTested)
        };
        assert!(one.accept(&[silent], &[], false, 0).is_err());
        let blocked = [report("Comprar", ReportedStatus::NotTested)];
        one.accept(&blocked, &[], false, 0).unwrap();
        assert_eq!(one.phase, TestRunPhase::Blocked);
    }
}
