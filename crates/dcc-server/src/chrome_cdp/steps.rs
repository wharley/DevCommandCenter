//! `dcc_chrome_steps`: several clicks, fills and keys on one page map in a
//! single call, in order, stopping at the first that fails, with the page
//! read once at the end. Each step goes through the same checks as its own
//! tool: a consequential click or key waits for the person in DCC.

use std::time::Duration;

use super::control::{
    clip, fill_text_ok, page_element, pressed, run_step, AllowedAction, AllowedWindow, AnchorView,
    Caller, ChromeControl, Pressed, Step, SETTLE,
};
use super::page::{Key, Page};
use super::page_script::ElementMode;
use crate::browser_click_approvals::browser_click_approvals;

pub const MAX_STEPS: usize = 20;
/// Time for the page to react before the next step.
const BETWEEN: Duration = Duration::from_millis(150);

/// One step as the agent wrote it.
pub enum PlannedStep {
    Click {
        reference: String,
    },
    Fill {
        reference: String,
        text: String,
    },
    Press {
        reference: String,
        key: Key,
        key_name: String,
    },
}

impl PlannedStep {
    fn reference(&self) -> &str {
        match self {
            Self::Click { reference }
            | Self::Fill { reference, .. }
            | Self::Press { reference, .. } => reference,
        }
    }
}

impl ChromeControl {
    pub async fn steps(
        &self,
        caller: &Caller,
        window: &AllowedWindow,
        anchor: &str,
        planned: Vec<PlannedStep>,
    ) -> Result<String, String> {
        if planned.is_empty() || planned.len() > MAX_STEPS {
            return Err(format!("give between 1 and {MAX_STEPS} steps"));
        }
        // Every ref and text is checked before anything runs.
        let mut resolved = Vec::with_capacity(planned.len());
        let mut view = None;
        for (index, step) in planned.into_iter().enumerate() {
            if let PlannedStep::Fill { text, .. } = &step {
                fill_text_ok(text).map_err(|error| format!("step {}: {error}", index + 1))?;
            }
            let (anchor_view, record) = self
                .anchored(caller, window, anchor, step.reference())
                .map_err(|error| format!("step {}: {error}", index + 1))?;
            view.get_or_insert(anchor_view);
            resolved.push((step, record));
        }
        let anchor = view.ok_or("no steps")?;
        let (connection, tab) = self.tab(window, Some(&anchor.target_id)).await?;
        let page = Page::attach(&connection, &tab.target_id)
            .await
            .map_err(|error| error.to_string())?;
        let total = resolved.len();
        let mut report = Vec::with_capacity(total);
        let mut stopped = false;
        for (index, (step, record)) in resolved.into_iter().enumerate() {
            let line = describe_step(index + 1, &step, &record.name);
            match self.run_one(caller, &page, &anchor, step, record).await {
                Ok(false) => report.push(format!("{line}: ok")),
                Ok(true) => report.push(format!("{line}: ok, after the person approved it in DCC")),
                Err(error) => {
                    report.push(format!("{line}: failed, {error}"));
                    stopped = index + 1 < total;
                    break;
                }
            }
            tokio::time::sleep(BETWEEN).await;
        }
        if stopped {
            report.push(format!(
                "Stopped there; the steps after it did not run (of {total})."
            ));
        }
        tokio::time::sleep(SETTLE).await;
        let read = self.read(&page, caller, window, &tab).await;
        page.detach().await;
        Ok(format!("Steps:\n{}\n\n{}", report.join("\n"), read?))
    }

    async fn run_one(
        &self,
        caller: &Caller,
        page: &Page<'_>,
        anchor: &AnchorView,
        step: PlannedStep,
        record: dcc_core::domain::browser_context::BrowserSemanticTargetRecord,
    ) -> Result<bool, String> {
        let (step, label) = match step {
            PlannedStep::Click { .. } => {
                let label = record.name.clone();
                let role = record.role.clone();
                (Step::Click(record), Some((role, label)))
            }
            PlannedStep::Fill { text, .. } => (Step::Fill(record, text), None),
            PlannedStep::Press { key, key_name, .. } => {
                let label = match pressed(&record.role, &key_name) {
                    Pressed::Control => Some(record.name.clone()),
                    Pressed::Form => {
                        page_element(page, &record, ElementMode::Submitter, "", anchor).await?
                            ["label"]
                            .as_str()
                            .map(str::to_string)
                    }
                    Pressed::Nothing => None,
                };
                (
                    Step::Press(record, key),
                    label.map(|label| ("button".to_string(), label)),
                )
            }
        };
        let allowed: Option<AllowedAction> = match label {
            Some((role, label)) => self.confirm(caller, &anchor.url, &role, &label).await?,
            None => None,
        };
        run_step(page, step, anchor).await?;
        let approved = allowed.is_some();
        if let Some(allowed) = allowed {
            browser_click_approvals().spent(&allowed.session_id, &allowed.url, &allowed.label);
        }
        Ok(approved)
    }
}

fn describe_step(number: usize, step: &PlannedStep, name: &str) -> String {
    let name = clip(name, 60);
    match step {
        PlannedStep::Click { reference } => format!("{number}. click {reference} \"{name}\""),
        PlannedStep::Fill { reference, .. } => format!("{number}. fill {reference} \"{name}\""),
        PlannedStep::Press {
            reference,
            key_name,
            ..
        } => format!("{number}. press {key_name} on {reference} \"{name}\""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_line_names_the_action_the_ref_and_the_element() {
        let click = PlannedStep::Click {
            reference: "e2".into(),
        };
        assert_eq!(describe_step(1, &click, "Somar"), "1. click e2 \"Somar\"");
        let fill = PlannedStep::Fill {
            reference: "e3".into(),
            text: "segredo".into(),
        };
        // The typed text stays out of the report.
        assert_eq!(describe_step(2, &fill, "Nome:"), "2. fill e3 \"Nome:\"");
        let press = PlannedStep::Press {
            reference: "e3".into(),
            key: Key::parse("Enter").unwrap(),
            key_name: "Enter".into(),
        };
        assert_eq!(
            describe_step(3, &press, "Nome:"),
            "3. press Enter on e3 \"Nome:\""
        );
    }
}
