//! Before an agent's click runs: is it consequential (`is_risky_click`),
//! and if so, did the person allow it (`browser_click_approvals`)? A
//! click on anything else goes on as before. A key that does the same
//! asks the same: Enter or Space on such a button, or Enter in a field of
//! a form whose submit button is one.

use crate::browser_click_approvals::{browser_click_approvals, is_deletion, is_risky_click, ClickDecision};
use crate::browser_commands::{
    browser_click_target, browser_enter_submitter, BrowserActionAnchor, BrowserPage,
};

/// A consequential click the person allowed; `spent` once it ran.
pub struct AllowedClick {
    session_id: String,
    url: String,
    label: String,
}

impl AllowedClick {
    /// It ran: the next one asks again.
    pub fn spent(self) {
        browser_click_approvals().spent(&self.session_id, &self.url, &self.label);
    }
}

/// `Ok` when the click may run (with the allowance to spend, for a
/// consequential one); otherwise why not, for the agent.
pub async fn confirm_risky_click(
    page: &BrowserPage,
    anchor: &BrowserActionAnchor,
    reference: &str,
    provider_id: &str,
) -> Result<Option<AllowedClick>, String> {
    // A stale reference fails in the action itself, as before.
    let Ok((role, label)) = browser_click_target(page, anchor, reference) else {
        return Ok(None);
    };
    if !is_risky_click(&role, &label) {
        return Ok(None);
    }
    ask_person(anchor, label, provider_id).await
}

/// The same for a key: `Ok` when it may go (with the allowance to spend).
pub async fn confirm_risky_press(
    page: &BrowserPage,
    anchor: &BrowserActionAnchor,
    reference: &str,
    key: &str,
    provider_id: &str,
) -> Result<Option<AllowedClick>, String> {
    let Ok((role, label)) = browser_click_target(page, anchor, reference) else {
        return Ok(None);
    };
    let label = match pressed(&role, key) {
        Pressed::Control => label,
        // A form with no submit button sends nothing the person must see;
        // an unanswered lookup is not that, so the key does not go.
        Pressed::Form => match browser_enter_submitter(page, anchor, reference).await? {
            Some(submitter) => submitter,
            None => return Ok(None),
        },
        Pressed::Nothing => return Ok(None),
    };
    if !is_risky_click("button", &label) {
        return Ok(None);
    }
    ask_person(anchor, label, provider_id).await
}

/// What a key on an element of `role` sets off.
#[derive(Debug, PartialEq, Eq)]
enum Pressed {
    /// The control itself, as a click would.
    Control,
    /// The submit button of the field's form, if it has one.
    Form,
    Nothing,
}

fn pressed(role: &str, key: &str) -> Pressed {
    match (role, key) {
        ("button" | "menuitem", "Enter" | "Space") | ("link", "Enter") => Pressed::Control,
        ("textbox" | "spinbutton" | "checkbox" | "radio", "Enter") => Pressed::Form,
        _ => Pressed::Nothing,
    }
}

/// The person already said so of this test environment: no card for it.
pub fn already_allowed(anchor: &BrowserActionAnchor, label: &str) -> bool {
    !is_deletion(label)
        && anchor
            .session_id
            .as_deref()
            .is_some_and(|session| crate::test_runs::test_runs().unasked(session, &anchor.url))
}

async fn ask_person(
    anchor: &BrowserActionAnchor,
    label: String,
    provider_id: &str,
) -> Result<Option<AllowedClick>, String> {
    let Some(session_id) = anchor.session_id.as_deref() else {
        return Err(needs_person());
    };
    if already_allowed(anchor, &label) {
        return Ok(None);
    }
    let listening = crate::http_api::native_browser_opens().connected();
    match browser_click_approvals()
        .ask(
            &anchor.workspace_id,
            session_id,
            provider_id,
            &anchor.url,
            &label,
            listening,
        )
        .await
    {
        ClickDecision::Allowed => Ok(Some(AllowedClick {
            session_id: session_id.to_string(),
            url: anchor.url.clone(),
            label,
        })),
        ClickDecision::Denied => Err("browser click was declined by the person".to_string()),
        ClickDecision::TimedOut | ClickDecision::Unavailable => Err(needs_person()),
    }
}

fn needs_person() -> String {
    "browser click needs the person: nobody approved it".to_string()
}

#[cfg(test)]
mod tests {
    use super::{pressed, Pressed};

    #[test]
    fn a_key_counts_when_it_presses_a_control_or_submits_a_form() {
        assert_eq!(pressed("button", "Enter"), Pressed::Control);
        assert_eq!(pressed("button", "Space"), Pressed::Control);
        assert_eq!(pressed("link", "Enter"), Pressed::Control);
        assert_eq!(pressed("textbox", "Enter"), Pressed::Form);
        assert_eq!(pressed("checkbox", "Enter"), Pressed::Form);
        // Moving around or a space in a field sets nothing off.
        assert_eq!(pressed("textbox", "Space"), Pressed::Nothing);
        assert_eq!(pressed("button", "Tab"), Pressed::Nothing);
        assert_eq!(pressed("link", "Space"), Pressed::Nothing);
        assert_eq!(pressed("textbox", "ArrowDown"), Pressed::Nothing);
    }
}
