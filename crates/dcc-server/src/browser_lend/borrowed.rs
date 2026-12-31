//! The machine's side: the computers whose DCC Browser its tasks' pages may
//! open in, and the pages open there now. A connection that drops keeps its
//! pages for [`GRACE`], for the same DCC to come back to them; what the
//! agent asks meanwhile, and what it was waiting for, is answered at once.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::browser_agent_requests::BrowserAgentRequestView;
use crate::http_api::{native_browser_bridge, BridgeReply};

/// How long a computer that dropped has to come back to its pages.
pub const GRACE: Duration = Duration::from_secs(20);
/// What an operation hears while the page's computer is out of reach.
pub const LEFT: &str = "the connection to the user's computer dropped";
/// Requests that stay on this machine, remembered at most.
const MAX_DECLINED: usize = 256;

/// (workspace, session): the conversation a page belongs to.
pub type Scope = (String, String);

/// What a computer is told, besides the operations (`stream`).
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    /// Open this request's page.
    Open(Value),
    /// The agent no longer waits for this request.
    Gone(String),
}

/// What it says of a request it was offered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// It has it (and may be asking the person).
    Taken,
    /// The person allows it: the page is opening.
    Allowed,
    Denied,
    /// Nobody answered there in time.
    Unanswered,
    /// It cannot open there, and why.
    Unable(String),
    /// The computer dropped.
    Left,
}

/// Where a page's operations go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    /// Not on a computer: this machine's own browser has it, or nobody.
    None,
    /// The computer listening as this one.
    Here(u64),
    /// A computer that dropped and may come back.
    Away,
}

type Close = Arc<dyn Fn(u64) + Send + Sync>;

struct Lender {
    id: u64,
    /// The running DCC: another one, on the same computer, has no pages.
    client: String,
    computer: String,
    calls: mpsc::UnboundedSender<Call>,
}

struct Page {
    scope: Scope,
    client: String,
    /// The person has it on screen.
    seen: bool,
    close: Close,
}

struct Offered {
    lender: u64,
    scope: Scope,
    said: mpsc::UnboundedSender<Said>,
}

#[derive(Default)]
struct State {
    /// The computers listening; the last one to arrive gets the pages.
    lenders: Vec<Lender>,
    next: u64,
    /// By the page's lifecycle token.
    pages: HashMap<u64, Page>,
    /// By request.
    offered: HashMap<String, Offered>,
    declined: HashSet<String>,
    /// Operations waiting for an answer: the page each is for.
    ops: HashMap<u64, u64>,
    /// Conversations whose page this machine's own browser has.
    own: HashSet<Scope>,
    /// Why the last page of a conversation could not go to a computer.
    why: HashMap<Scope, String>,
    /// The last computer that listened, by name.
    known: Option<String>,
}

#[derive(Default)]
pub struct Borrowed {
    state: Mutex<State>,
}

/// The one of this process.
pub fn borrowed() -> &'static Borrowed {
    static BORROWED: OnceLock<Borrowed> = OnceLock::new();
    BORROWED.get_or_init(Borrowed::default)
}

/// A computer listening; dropped, it left.
pub struct Listening {
    borrowed: &'static Borrowed,
    pub id: u64,
    pub calls: mpsc::UnboundedReceiver<Call>,
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.borrowed.left(self.id);
    }
}

impl Borrowed {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `computer`, running as `client`, takes pages from here on.
    pub fn listen(&'static self, computer: &str, client: &str) -> Listening {
        let (sender, calls) = mpsc::unbounded_channel();
        let mut state = self.lock();
        state.next += 1;
        let id = state.next;
        state.lenders.push(Lender {
            id,
            client: client.to_string(),
            computer: computer.to_string(),
            calls: sender,
        });
        state.known = Some(computer.to_string());
        Listening {
            borrowed: self,
            id,
            calls,
        }
    }

    /// The connection dropped: what it was asked ends now, its pages after
    /// [`GRACE`] unless the same DCC comes back.
    fn left(&'static self, id: u64) {
        let (client, waiting) = {
            let mut state = self.lock();
            let Some(index) = state.lenders.iter().position(|lender| lender.id == id) else {
                return;
            };
            let client = state.lenders.remove(index).client;
            state.offered.retain(|_, offered| {
                if offered.lender == id {
                    let _ = offered.said.send(Said::Left);
                }
                offered.lender != id
            });
            let back = state.lenders.iter().any(|lender| lender.client == client);
            let waiting: Vec<u64> = state
                .ops
                .iter()
                .filter(|(_, page)| {
                    state
                        .pages
                        .get(page)
                        .is_none_or(|page| page.client == client)
                })
                .map(|(op, _)| *op)
                .collect();
            for op in &waiting {
                state.ops.remove(op);
            }
            ((!back).then_some(client), waiting)
        };
        for op in waiting {
            native_browser_bridge().reply(op, dropped());
        }
        let Some(client) = client else {
            return;
        };
        if self.lock().pages.values().any(|page| page.client == client) {
            tokio::spawn(async move {
                tokio::time::sleep(GRACE).await;
                self.give_up(&client);
            });
        }
    }

    /// Its pages are gone, unless it came back.
    fn give_up(&self, client: &str) {
        let gone: Vec<(u64, Close)> = {
            let mut state = self.lock();
            if state.lenders.iter().any(|lender| lender.client == client) {
                return;
            }
            let tokens: Vec<u64> = state
                .pages
                .iter()
                .filter(|(_, page)| page.client == client)
                .map(|(token, _)| *token)
                .collect();
            tokens
                .into_iter()
                .filter_map(|token| Some((token, state.pages.remove(&token)?.close)))
                .collect()
        };
        for (token, close) in gone {
            close(token);
        }
    }

    /// The computer that listens now, by name.
    pub fn computer(&self) -> Option<String> {
        self.lock()
            .lenders
            .last()
            .map(|lender| lender.computer.clone())
    }

    /// The one that listens, or the last that did.
    pub fn known(&self) -> Option<String> {
        self.computer().or_else(|| self.lock().known.clone())
    }

    /// Whether this open goes to a computer: never a test, whose logins are
    /// the project's own, nor one that already could not open there.
    pub fn takes(&self, request: &BrowserAgentRequestView) -> bool {
        let state = self.lock();
        request.test_profile.is_none()
            && !state.lenders.is_empty()
            && !state.declined.contains(&request.request_id)
    }

    /// Offers the open to the computer that listens; what it says comes on
    /// the receiver.
    pub fn offer(
        &self,
        request: &BrowserAgentRequestView,
    ) -> Option<mpsc::UnboundedReceiver<Said>> {
        if !self.takes(request) {
            return None;
        }
        let call = Call::Open(serde_json::to_value(request).ok()?);
        let mut state = self.lock();
        let lender = state
            .lenders
            .iter()
            .rev()
            .find(|lender| lender.calls.send(call.clone()).is_ok())?
            .id;
        let (said, hears) = mpsc::unbounded_channel();
        state.offered.insert(
            request.request_id.clone(),
            Offered {
                lender,
                scope: (request.workspace_id.clone(), request.session_id.clone()),
                said,
            },
        );
        Some(hears)
    }

    /// Nobody to offer it to: an earlier page's reason is not this one's.
    pub fn not_offered(&self, request: &BrowserAgentRequestView) {
        let mut state = self.lock();
        if !state.declined.contains(&request.request_id) {
            let scope = (request.workspace_id.clone(), request.session_id.clone());
            state.why.remove(&scope);
        }
    }

    /// The computer's word on a request; false when nobody waits for it.
    pub fn said(&self, request_id: &str, said: Said) -> bool {
        self.lock()
            .offered
            .get(request_id)
            .is_some_and(|offered| offered.said.send(said).is_ok())
    }

    /// The offer is over. `declined`: this request stays on this machine.
    pub fn settled(&self, request_id: &str, declined: bool) {
        let mut state = self.lock();
        let offered = state.offered.remove(request_id);
        if let Some(offered) = offered {
            // Its card there, if the person did not answer it, goes away.
            if let Some(lender) = state.lenders.iter().find(|it| it.id == offered.lender) {
                let _ = lender.calls.send(Call::Gone(request_id.to_string()));
            }
        }
        if declined {
            if state.declined.len() >= MAX_DECLINED {
                state.declined.clear();
            }
            state.declined.insert(request_id.to_string());
        }
    }

    /// Whether a Browser on the person's computer may be this conversation's
    /// page: its agent asked for it, or this machine's browser has none.
    pub fn may_attach(&self, scope: &Scope) -> bool {
        let state = self.lock();
        state
            .offered
            .values()
            .any(|offered| offered.scope == *scope)
            || !state.own.contains(scope)
    }

    /// The page is open on `client`'s computer.
    pub fn lend(&self, token: u64, scope: Scope, client: &str, close: Close) {
        let mut state = self.lock();
        state.pages.retain(|_, page| page.scope != scope);
        state.own.remove(&scope);
        state.why.remove(&scope);
        state.pages.insert(
            token,
            Page {
                scope,
                client: client.to_string(),
                seen: false,
                close,
            },
        );
    }

    pub fn holder(&self, token: u64) -> Holder {
        let state = self.lock();
        let Some(page) = state.pages.get(&token) else {
            return Holder::None;
        };
        state
            .lenders
            .iter()
            .rev()
            .find(|lender| lender.client == page.client)
            .map_or(Holder::Away, |lender| Holder::Here(lender.id))
    }

    /// An operation went to its page's computer and is awaited.
    pub fn asked(&self, op: u64, token: u64) {
        self.lock().ops.insert(op, token);
    }

    pub fn answered(&self, op: u64) {
        self.lock().ops.remove(&op);
    }

    /// The person has the page on screen, or not.
    pub fn saw(&self, token: u64, seen: bool) {
        if let Some(page) = self.lock().pages.get_mut(&token) {
            page.seen = seen;
        }
    }

    pub fn closed(&self, token: u64) {
        self.lock().pages.remove(&token);
    }

    /// Whether the conversation's page is on the person's computer, and if
    /// so whether they have it on screen.
    pub fn seen(&self, workspace: &str, session: &str) -> Option<bool> {
        self.lock()
            .pages
            .values()
            .find(|page| page.scope.0 == workspace && page.scope.1 == session)
            .map(|page| page.seen)
    }

    /// The next page of this conversation opens on this machine because of
    /// `why`.
    pub fn stays_here(&self, scope: Scope, why: String) {
        self.lock().why.insert(scope, why);
    }

    /// This machine's own browser opened the conversation's page.
    pub fn opened_here(&self, scope: Scope) {
        let mut state = self.lock();
        state.pages.retain(|_, page| page.scope != scope);
        state.own.insert(scope);
    }

    pub fn closed_here(&self, scope: &Scope) {
        let mut state = self.lock();
        state.own.remove(scope);
        state.why.remove(scope);
    }

    /// This machine's browser ended, with every page of its own.
    pub fn all_closed_here(&self) {
        let mut state = self.lock();
        state.own.clear();
        state.why.clear();
    }

    /// Why the conversation's page is on this machine, when a computer
    /// could not have it.
    pub fn why_here(&self, workspace: &str, session: &str) -> Option<String> {
        self.lock()
            .why
            .get(&(workspace.to_string(), session.to_string()))
            .cloned()
    }
}

/// The answer to an operation whose page's computer dropped.
pub fn dropped() -> BridgeReply {
    BridgeReply {
        ok: false,
        raw: None,
        error: Some(LEFT.to_string()),
    }
}

/// Another computer's report of a page, as the requests carry it.
pub fn said_of(state: &str, why: Option<String>) -> Option<Said> {
    Some(match state {
        "taken" => Said::Taken,
        "allowed" => Said::Allowed,
        "denied" => Said::Denied,
        "unanswered" => Said::Unanswered,
        "unable" => Said::Unable(why.unwrap_or_default()),
        _ => return None,
    })
}

/// A call as its stream event.
pub fn event_of(call: Call) -> (&'static str, Value) {
    match call {
        Call::Open(request) => (super::stream::OPEN, request),
        Call::Gone(request) => (super::stream::GONE, json!({ "requestId": request })),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    pub fn leak() -> &'static Borrowed {
        Box::leak(Box::default())
    }

    pub fn request(id: &str) -> BrowserAgentRequestView {
        BrowserAgentRequestView {
            request_id: id.into(),
            workspace_id: "w".into(),
            session_id: "s".into(),
            provider_id: "claude".into(),
            url: "https://vercel.com/".into(),
            reason: "ver o deploy".into(),
            expires_at_ms: u64::MAX,
            preapproved: true,
            test_profile: None,
        }
    }

    fn scope() -> Scope {
        ("w".into(), "s".into())
    }

    fn closing(into: &Arc<AtomicU64>) -> Close {
        let into = into.clone();
        Arc::new(move |token| into.store(token, Ordering::SeqCst))
    }

    #[tokio::test]
    async fn an_open_goes_to_the_computer_that_listens_except_a_tests() {
        let borrowed = leak();
        assert!(borrowed.offer(&request("r-0")).is_none(), "nobody listens");
        let mut mac = borrowed.listen("Mac", "c-1");
        let mut hears = borrowed.offer(&request("r-1")).unwrap();
        assert!(
            matches!(mac.calls.recv().await, Some(Call::Open(asked)) if asked["requestId"] == "r-1")
        );
        assert!(borrowed.said("r-1", Said::Taken));
        assert_eq!(hears.recv().await, Some(Said::Taken));
        borrowed.settled("r-1", true);
        assert_eq!(mac.calls.recv().await, Some(Call::Gone("r-1".into())));
        assert!(!borrowed.said("r-1", Said::Allowed), "over");
        assert!(borrowed.offer(&request("r-1")).is_none(), "it stays here");
        let test = BrowserAgentRequestView {
            test_profile: Some("p".into()),
            ..request("r-2")
        };
        assert!(borrowed.offer(&test).is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn a_drop_ends_the_wait_and_keeps_the_page_for_the_same_dcc() {
        let borrowed = leak();
        let closed = Arc::new(AtomicU64::new(0));
        let mac = borrowed.listen("Mac", "c-1");
        borrowed.lend(7, scope(), "c-1", closing(&closed));
        assert_eq!(borrowed.holder(7), Holder::Here(mac.id));
        let mut hears = borrowed.offer(&request("r-1")).unwrap();
        // An operation on its way when the connection drops.
        let mut native = native_browser_bridge().subscribe();
        let answer = native_browser_bridge()
            .request(7_001, crate::http_api::BridgeOpKind::Snapshot)
            .unwrap();
        let op = loop {
            let op = native.recv().await.unwrap();
            if op.token == 7_001 {
                break op.op_id;
            }
        };
        borrowed.asked(op, 7);
        drop(mac);
        assert_eq!(answer.await.unwrap().error.as_deref(), Some(LEFT));
        assert_eq!(hears.recv().await, Some(Said::Left));
        assert_eq!(borrowed.holder(7), Holder::Away);
        // Back within the grace: the same page.
        let again = borrowed.listen("Mac", "c-1");
        tokio::time::sleep(GRACE * 2).await;
        assert_eq!(borrowed.holder(7), Holder::Here(again.id));
        assert_eq!(closed.load(Ordering::SeqCst), 0);
        // DCC restarted there: another client, without the pages.
        drop(again);
        let _restarted = borrowed.listen("Mac", "c-2");
        tokio::time::sleep(GRACE * 2).await;
        assert_eq!(closed.load(Ordering::SeqCst), 7);
        assert_eq!(borrowed.holder(7), Holder::None);
    }

    #[test]
    fn a_page_of_this_machines_browser_is_not_replaced_by_one_nobody_asked_for() {
        let borrowed = Borrowed::default();
        assert!(borrowed.may_attach(&scope()));
        borrowed.lend(3, scope(), "c-1", Arc::new(|_| {}));
        assert_eq!(borrowed.seen("w", "s"), Some(false));
        borrowed.saw(3, true);
        assert_eq!(borrowed.seen("w", "s"), Some(true));
        borrowed.stays_here(scope(), "port 3000 is in use".into());
        borrowed.opened_here(scope());
        assert_eq!(borrowed.seen("w", "s"), None);
        assert_eq!(
            borrowed.why_here("w", "s").as_deref(),
            Some("port 3000 is in use")
        );
        assert!(!borrowed.may_attach(&scope()));
        borrowed.closed_here(&scope());
        assert!(borrowed.may_attach(&scope()));
    }
}
