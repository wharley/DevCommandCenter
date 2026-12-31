//! The code a page sent the person (SMS, e-mail) or that only their app
//! makes: they give it on the test's card, here or on the phone, and DCC
//! types it. Nothing of it is kept, and the agent hears only whether the
//! page took it.

use super::*;

/// The step may still be coming up when the agent stops for the person.
const LOOKS: u32 = 4;
/// With an error already showing, nothing new on the page says "refused".
const REFUSED_BEFORE_WAIT: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeEnd {
    /// The page went on.
    Taken,
    Refused,
    /// The page no longer asks for a code, or is not where it may be typed.
    NotAsked,
    Stopped,
}

/// Whether the page asks for a code, at an address one may be typed at.
pub async fn asks_for_code(
    state: &BrowserPage,
    sessions: &SessionCommandState,
    workspace_id: &str,
    session_id: &str,
    enters: impl Fn(&str) -> bool,
) -> bool {
    let _operation = state.operation_lock.lock().await;
    let account = TestAccount::default();
    let hand = Hand {
        state,
        sessions,
        workspace_id,
        session_id,
        account: &account,
        code: Zeroizing::default(),
    };
    for look in 0..LOOKS {
        if look > 0 {
            tokio::time::sleep(LOOK_EVERY).await;
        }
        match hand.look().await {
            Ok(Some(look)) if look.step == Step::Code => return enters(&look.origin),
            Ok(Some(look)) if look.step != Step::None => return false,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
pub async fn type_code(
    state: &BrowserPage,
    sessions: &SessionCommandState,
    workspace_id: &str,
    session_id: &str,
    code: Zeroizing<String>,
    enters: impl Fn(&str) -> bool,
    stopped: impl Fn() -> bool,
) -> Result<CodeEnd, String> {
    let _operation = state.operation_lock.lock().await;
    let account = TestAccount::default();
    let hand = Hand {
        state,
        sessions,
        workspace_id,
        session_id,
        account: &account,
        code,
    };
    let result = typed(&hand, enters, stopped).await;
    if !matches!(result, Ok(CodeEnd::Taken)) {
        let _ = hand.run("clean", None).await;
    }
    invalidate_semantic_map_for_scope(state, workspace_id, Some(session_id));
    clear_browser_evidence_captures(state);
    result
}

async fn typed(
    hand: &Hand<'_>,
    enters: impl Fn(&str) -> bool,
    stopped: impl Fn() -> bool,
) -> Result<CodeEnd, String> {
    let Some(now) = hand.look().await?.filter(|look| look.step == Step::Code) else {
        return Ok(CodeEnd::NotAsked);
    };
    if !enters(&now.origin) {
        return Ok(CodeEnd::NotAsked);
    }
    let patience = if now.refused {
        REFUSED_BEFORE_WAIT
    } else {
        STEP_WAIT
    };
    let ended = || stopped().then_some(SignInEnd::Stopped);
    Ok(match send(hand, &now, patience, &ended).await? {
        Sent::Next(_) | Sent::Past => CodeEnd::Taken,
        Sent::Refused(_) => CodeEnd::Refused,
        Sent::Ended(SignInEnd::Stopped) => CodeEnd::Stopped,
        // A CAPTCHA came up: the person goes on, on the page.
        Sent::Ended(_) => CodeEnd::NotAsked,
    })
}
