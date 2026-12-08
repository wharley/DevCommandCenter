//! Before an agent's click runs: is it consequential (`is_risky_click`),
//! and if so, did the person allow it (`browser_click_approvals`)? A
//! click on anything else goes on as before.

use crate::browser_click_approvals::{browser_click_approvals, is_risky_click, ClickDecision};
use crate::browser_commands::{browser_click_target, BrowserActionAnchor, BrowserPage};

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
    let Some(session_id) = anchor.session_id.as_deref() else {
        return Err(needs_person());
    };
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
