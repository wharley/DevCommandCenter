//! Where an agent's page opens: on the person's computer while DCC is open
//! there, else in this machine's own browser. A request offered to the
//! computer is taken (no card of this machine asks for it meanwhile) and
//! comes back here when that computer cannot open it, does not answer, or
//! drops: the page then opens here if the task needs no prompt or the person
//! allowed it, and asks as any other does if not.

use std::time::Duration;

use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::Instant;

use super::borrowed::{borrowed, Borrowed, Said};
use crate::browser_agent_requests::{BrowserAgentRequestBroker, BrowserAgentRequestView};
use crate::http_api::native_browser_opens;

/// A computer says it has the request within this, or it is gone before its
/// connection says so (asleep, its network dropped).
const TAKEN_WITHIN: Duration = Duration::from_secs(10);
/// Allowed there, the page is open within this (Orca's page creation).
const OPEN_WITHIN: Duration = Duration::from_secs(30);
/// How often the agent is checked to be still waiting.
const LOOK: Duration = Duration::from_secs(1);

/// Offers what waits to the computer that listens. Called on the browser
/// host's tick, before it looks at what is left for itself.
pub fn offer_waiting(broker: &BrowserAgentRequestBroker) {
    for request in broker.pending_all() {
        let Some(hears) = borrowed().offer(&request) else {
            borrowed().not_offered(&request);
            continue;
        };
        if broker.claim(&request.request_id).is_none() {
            borrowed().settled(&request.request_id, false);
            continue;
        }
        tokio::spawn(follow(borrowed(), broker.clone(), request, hears));
    }
}

/// How an offer ended.
#[derive(Debug, PartialEq, Eq)]
enum End {
    /// Opened there, or the agent stopped waiting.
    Over,
    Denied,
    /// Back to this machine, and why; `allowed` by the person already.
    Here {
        why: String,
        allowed: bool,
    },
}

async fn follow(
    borrowed: &'static Borrowed,
    broker: BrowserAgentRequestBroker,
    request: BrowserAgentRequestView,
    hears: UnboundedReceiver<Said>,
) {
    let id = request.request_id.clone();
    match wait(&broker, &id, hears).await {
        End::Over => borrowed.settled(&id, false),
        End::Denied => {
            borrowed.settled(&id, false);
            broker.refuse(&id);
        }
        End::Here { why, allowed } => {
            borrowed.settled(&id, true);
            borrowed.stays_here(
                (request.workspace_id.clone(), request.session_id.clone()),
                why.clone(),
            );
            if !allowed && !request.preapproved {
                broker.unclaim(&id);
                return;
            }
            let here = serde_json::to_value(&request)
                .is_ok_and(|request| native_browser_opens().approved(request));
            if !here {
                broker.fail(&id, &why);
            }
        }
    }
}

async fn wait(
    broker: &BrowserAgentRequestBroker,
    id: &str,
    mut hears: UnboundedReceiver<Said>,
) -> End {
    let mut allowed = false;
    let mut until = Some(Instant::now() + TAKEN_WITHIN);
    let here = |why: &str, allowed| End::Here {
        why: why.to_string(),
        allowed,
    };
    loop {
        tokio::select! {
            said = hears.recv() => match said {
                Some(Said::Taken) => until = None,
                Some(Said::Allowed) => {
                    allowed = true;
                    until = Some(Instant::now() + OPEN_WITHIN);
                }
                Some(Said::Denied) => return End::Denied,
                Some(Said::Unanswered) => {
                    return here("the user did not answer on their computer", allowed)
                }
                Some(Said::Unable(why)) => return here(&why, allowed),
                Some(Said::Left) | None => {
                    return here("the connection to the user's computer dropped", allowed)
                }
            },
            _ = tokio::time::sleep(LOOK) => {
                if !broker.is_open(id) {
                    return End::Over;
                }
                if until.is_some_and(|until| Instant::now() >= until) {
                    return here("the user's computer did not open the page", allowed);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::borrowed::tests::leak;
    use super::*;
    use crate::browser_agent_requests::{BrowserAgentOpenStatus, BrowserAgentRequestScope};

    /// An agent waiting on `broker`, its request claimed as the offer does.
    async fn asking(
        broker: &BrowserAgentRequestBroker,
        preapproved: bool,
    ) -> (
        BrowserAgentRequestView,
        tokio::task::JoinHandle<crate::browser_agent_requests::BrowserAgentOpenResult>,
    ) {
        let waiting = {
            let broker = broker.clone();
            tokio::spawn(async move {
                broker
                    .request_open_with(
                        BrowserAgentRequestScope {
                            workspace_id: "w".into(),
                            session_id: "s".into(),
                            provider_id: "codex".into(),
                            lease_id: "l".into(),
                        },
                        "https://vercel.com/".into(),
                        "ver".into(),
                        preapproved,
                        None,
                    )
                    .await
            })
        };
        let request = loop {
            if let Some(request) = broker.pending_all().pop() {
                break request;
            }
            tokio::task::yield_now().await;
        };
        broker.claim(&request.request_id).unwrap();
        (request, waiting)
    }

    #[tokio::test]
    async fn a_no_there_is_a_no_and_a_request_that_needs_an_answer_asks_here() {
        let broker = BrowserAgentRequestBroker::default();
        let borrowed = leak();
        let _mac = borrowed.listen("Mac", "c-1");
        let (request, waiting) = asking(&broker, true).await;
        let hears = borrowed.offer(&request).unwrap();
        let id = request.request_id.clone();
        borrowed.said(&id, Said::Taken);
        borrowed.said(&id, Said::Denied);
        follow(borrowed, broker.clone(), request, hears).await;
        assert_eq!(
            waiting.await.unwrap().status,
            BrowserAgentOpenStatus::Denied
        );
        // One that needs a prompt and could not open there: this machine asks.
        let (request, waiting) = asking(&broker, false).await;
        assert!(broker.pending_all().is_empty(), "taken");
        let hears = borrowed.offer(&request).unwrap();
        borrowed.said(&request.request_id, Said::Unable("no window".into()));
        follow(borrowed, broker.clone(), request.clone(), hears).await;
        assert_eq!(broker.pending_all(), [request.clone()]);
        assert!(!borrowed.takes(&request), "not offered again");
        assert_eq!(borrowed.why_here("w", "s").as_deref(), Some("no window"));
        waiting.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn a_computer_that_does_not_open_it_gives_it_back() {
        let broker = BrowserAgentRequestBroker::default();
        let (request, waiting) = asking(&broker, true).await;
        let (said, hears) = tokio::sync::mpsc::unbounded_channel();
        let end = wait(&broker, &request.request_id, hears).await;
        assert!(matches!(end, End::Here { allowed: false, .. }), "asleep");
        drop(said);
        let (said, hears) = tokio::sync::mpsc::unbounded_channel();
        said.send(Said::Taken).unwrap();
        said.send(Said::Allowed).unwrap();
        let end = wait(&broker, &request.request_id, hears).await;
        assert!(matches!(end, End::Here { allowed: true, .. }));
        // The agent gave up: nothing opens anywhere.
        waiting.abort();
        let _ = waiting.await;
        let (_said, hears) = tokio::sync::mpsc::unbounded_channel();
        assert_eq!(wait(&broker, &request.request_id, hears).await, End::Over);
    }
}
