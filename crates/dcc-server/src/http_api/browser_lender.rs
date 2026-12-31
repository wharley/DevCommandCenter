//! This computer's DCC Browser for the tasks of the paired machines
//! (`browser_lend`). It listens to each machine while the native app is
//! open; asks the person the first time a task opens a page here; hands the
//! page to the native app like a local one; and carries its operations and
//! reports between the two. The page's tokens and operations have numbers
//! of their own here ([`LENT`] and up), so the native app and its Browser
//! know nothing of the machine. A machine reaches the pages its allowed
//! tasks opened here and nothing else, and never writes a cookie.
//!
//! `POST /api/v1/browser/bridge/machine-port` `{workspaceId, url}` brings
//! the `localhost` of a machine's task here, for an address of the person's.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use super::browser_bridge::DesktopBrowser;
use super::device_lender::conversation;
use super::machine_lists::{lists, Reach};
use super::machine_tasks::{id as plain_id, machine_json};
use super::*;
use crate::agent_requests::now_ms;
use crate::browser_lend::borrowed::Said;
use crate::browser_lend::permission::{permission, Decision, LendRequest, PREAPPROVED_ASK};
use crate::browser_lend::{ports, stream};
use crate::machine_link::StreamItem;

/// Where the numbers of the machines' pages and operations start here.
const LENT: u64 = 1 << 50;
/// How often the machines, and whether the app is open, are looked at.
const EVERY: Duration = Duration::from_secs(2);
/// A machine that does not know this stream (an older DCC) ends it at once:
/// it is tried again after this.
const RETRY: Duration = Duration::from_secs(30);
/// Operations whose answer never came are forgotten past this many.
const MAX_OPS: usize = 512;

const PATH: &str = "/api/v1/browser-lend";
/// The requests' ids here: the same request may come back as one of the
/// machine's own, to open there.
const HERE: &str = "bl-";

/// A machine's task's page, open here.
#[derive(Clone)]
struct Page {
    machine: String,
    /// Its lifecycle token on the machine.
    token: u64,
    workspace: String,
    session: Option<String>,
}

#[derive(Default)]
struct Pages {
    last: u64,
    pages: HashMap<u64, Page>,
    /// Operations being answered: the machine's number of each.
    ops: BTreeMap<u64, (String, u64)>,
}

fn state() -> MutexGuard<'static, Pages> {
    static STATE: OnceLock<Mutex<Pages>> = OnceLock::new();
    STATE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

impl Pages {
    fn number(&mut self) -> u64 {
        self.last += 1;
        LENT + self.last
    }

    fn page_of(&self, machine: &str, token: u64) -> Option<(u64, Page)> {
        self.pages
            .iter()
            .find(|(_, page)| page.machine == machine && page.token == token)
            .map(|(number, page)| (*number, page.clone()))
    }

    /// A page the machine just numbered. Its numbers start over with it: an
    /// older page with this one is from before, and no longer its.
    fn opened(&mut self, page: Page) -> u64 {
        if let Some((before, _)) = self.page_of(&page.machine, page.token) {
            self.pages.remove(&before);
        }
        let number = self.number();
        self.pages.insert(number, page);
        number
    }

    /// A machine's operation in this computer's numbers, its answer awaited.
    fn ours(&mut self, machine: &str, op: BridgeOp) -> Option<BridgeOp> {
        let (token, _) = self.page_of(machine, op.token)?;
        let op_id = self.number();
        if stream::awaited(&op.kind) {
            self.ops.insert(op_id, (machine.to_string(), op.op_id));
            while self.ops.len() > MAX_OPS {
                self.ops.pop_first();
            }
        }
        Some(BridgeOp {
            op_id,
            token,
            kind: op.kind,
        })
    }
}

/// A page or an operation of a machine's.
pub(super) fn is_lent(number: u64) -> bool {
    number >= LENT
}

/// This running DCC, for the machines to know it when it comes back.
fn client() -> &'static str {
    static CLIENT: OnceLock<String> = OnceLock::new();
    CLIENT.get_or_init(|| uuid::Uuid::new_v4().simple().to_string())
}

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/browser/bridge/machine-port", post(machine_port))
}

/// Listens for the life of the process, while the native app is open.
pub(crate) fn start(backend: Arc<HttpBackend>) {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }
    crate::runtime::spawn(async move {
        let following: Arc<Mutex<HashSet<String>>> = Arc::default();
        loop {
            tokio::time::sleep(EVERY).await;
            if !app_is_open() {
                continue;
            }
            for tasks in lists().all() {
                let new = tasks.reach == Reach::Online
                    && following
                        .lock()
                        .is_ok_and(|mut following| following.insert(tasks.machine.clone()));
                if !new {
                    continue;
                }
                let (backend, following) = (backend.clone(), following.clone());
                crate::runtime::spawn(async move {
                    let since = Instant::now();
                    listen(&backend, &tasks.machine).await;
                    if since.elapsed() < EVERY {
                        tokio::time::sleep(RETRY).await;
                    }
                    if let Ok(mut following) = following.lock() {
                        following.remove(&tasks.machine);
                    }
                });
            }
        }
    });
}

/// The native app is here to show pages; a machine's own browser, which
/// listens to the same opens, shows none of another machine's.
fn app_is_open() -> bool {
    native_browser_opens().connected() && !crate::browser_lend::place::hosts_pages()
}

/// One machine's opens and operations, until its stream ends.
async fn listen(backend: &Arc<HttpBackend>, machine: &str) {
    let computer = tokio::task::spawn_blocking(crate::machines::this_computer_name)
        .await
        .unwrap_or_default();
    let computer: String = url::form_urlencoded::byte_serialize(computer.as_bytes()).collect();
    let path = format!("{}?computer={computer}&client={}", stream::PATH, client());
    let Ok(mut events) = backend.machines().subscribe(machine, &path).await else {
        return;
    };
    let mut look = tokio::time::interval(EVERY);
    loop {
        tokio::select! {
            item = events.recv() => match item {
                Some(StreamItem::Event(event)) => match event.event.as_str() {
                    stream::OPEN => {
                        let (backend, machine) = (backend.clone(), machine.to_string());
                        crate::runtime::spawn(async move {
                            open(&backend, &machine, event.data).await
                        });
                    }
                    stream::GONE => {
                        if let Some(id) = event.data["requestId"].as_str() {
                            permission().gone(&format!("{HERE}{id}"));
                        }
                    }
                    stream::OP => operation(backend, machine, event.data),
                    _ => {}
                },
                Some(StreamItem::End(_)) | None => return,
            },
            // The app closed: the machine opens its own pages again.
            _ = look.tick() => if !app_is_open() {
                return;
            },
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asked {
    request_id: String,
    workspace_id: String,
    session_id: String,
    provider_id: String,
    url: String,
    reason: String,
    #[serde(default)]
    preapproved: bool,
    #[serde(default)]
    expires_at_ms: u64,
}

/// A page one of the machine's agents wants: opened here, or why not.
async fn open(backend: &Arc<HttpBackend>, machine: &str, data: Value) {
    let Ok(asked) = serde_json::from_value::<Asked>(data) else {
        return;
    };
    let Ok(id) = plain_id(&asked.request_id).map(str::to_string) else {
        return;
    };
    if !tell(backend, machine, &id, Said::Taken).await {
        return;
    }
    let said = match place(backend, machine, &asked).await {
        Ok(view) => {
            if !tell(backend, machine, &id, Said::Allowed).await {
                return;
            }
            let opening =
                serde_json::to_value(&view).is_ok_and(|view| native_browser_opens().approved(view));
            if opening {
                return;
            }
            Said::Unable("DCC closed on the user's computer".into())
        }
        Err(said) => said,
    };
    tell(backend, machine, &id, said).await;
}

/// Tells the machine what became of its request; false when its agent no
/// longer waits.
async fn tell(backend: &Arc<HttpBackend>, machine: &str, id: &str, said: Said) -> bool {
    let (state, why) = match said {
        Said::Taken => ("taken", None),
        Said::Allowed => ("allowed", None),
        Said::Denied => ("denied", None),
        Said::Unanswered => ("unanswered", None),
        Said::Unable(why) => ("unable", Some(why)),
        Said::Left => return false,
    };
    let body = json!({ "state": state, "why": why });
    machine_json(
        backend,
        machine,
        "POST",
        &format!("{PATH}/opens/{id}"),
        Some(&body),
    )
    .await
    .is_ok_and(|answer| answer["waiting"] == true)
}

/// The page may open here: allowed by the person, on an address that means
/// here what it means there.
async fn place(
    backend: &Arc<HttpBackend>,
    machine: &str,
    asked: &Asked,
) -> Result<LendRequest, Said> {
    // What a machine sends is checked again here.
    crate::browser_commands::validate_browser_url(&asked.url).map_err(Said::Unable)?;
    if ports::on_private_network(&asked.url) {
        return Err(Said::Unable(
            "the address is of a private network, which this machine and the user's computer do not share".into(),
        ));
    }
    let known = conversation(backend, machine, &asked.session_id)
        .await
        .map_err(Said::Unable)?;
    if known.task != asked.workspace_id {
        return Err(Said::Unable("the task is not this conversation's".into()));
    }
    let before = permission().allowed(machine, &known.task);
    let waits = if asked.preapproved {
        PREAPPROVED_ASK
    } else {
        crate::browser_lend::permission::ASK
    };
    let mut view = LendRequest {
        request_id: format!("{HERE}{}", asked.request_id),
        kind: "lend",
        workspace_id: known.task,
        session_id: asked.session_id.clone(),
        provider_id: asked.provider_id.clone(),
        machine: lists()
            .reach_of(machine)
            .map(|(name, _)| name)
            .unwrap_or_default(),
        machine_id: machine.to_string(),
        url: asked.url.clone(),
        reason: asked.reason.chars().take(500).collect(),
        expires_at_ms: (now_ms() + waits.as_millis() as u64).min(match asked.expires_at_ms {
            0 => u64::MAX,
            expires => expires,
        }),
        here: true,
        preapproved: false,
    };
    match permission().ask(view.clone()).await {
        Decision::Allowed => {}
        Decision::Denied => return Err(Said::Denied),
        Decision::Unanswered => return Err(Said::Unanswered),
    }
    bring(backend, machine, &view.workspace_id, &view.url)
        .await
        .map_err(Said::Unable)?;
    view.preapproved = before;
    Ok(view)
}

/// The machine's `localhost` of `url`, on this computer; nothing to do for
/// any other address.
async fn bring(
    backend: &Arc<HttpBackend>,
    machine: &str,
    task: &str,
    url: &str,
) -> Result<(), String> {
    let Some(port) = ports::own_port(url) else {
        return Ok(());
    };
    let task = plain_id(task).map_err(|_| "unknown task")?;
    let others = machine_json(
        backend,
        machine,
        "GET",
        &format!("{PATH}/ports/{task}"),
        None,
    )
    .await
    .ok()
    .and_then(|answer| serde_json::from_value(answer["ports"].clone()).ok())
    .unwrap_or_default();
    ports::bring(machine, task, port, others).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PortInput {
    workspace_id: String,
    url: String,
}

async fn machine_port(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<PortInput>,
) -> Result<Json<Value>, HttpApiError> {
    let machine = lists()
        .machine_of_task(&input.workspace_id)
        .ok_or_else(|| HttpApiError::not_found("a tarefa não é de uma máquina"))?;
    bring(&backend, &machine, &input.workspace_id, &input.url)
        .await
        .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!({ "ok": true })))
}

/// An operation of a machine's agent, for the native app's page.
fn operation(backend: &Arc<HttpBackend>, machine: &str, data: Value) {
    let Ok(op) = serde_json::from_value::<BridgeOp>(data) else {
        return;
    };
    let page = state().page_of(machine, op.token).map(|(_, page)| page);
    let allowed = page
        .as_ref()
        .is_some_and(|page| permission().allowed(machine, &page.workspace));
    if let Some(why) = refused(page.is_some(), allowed, &op.kind) {
        answer_later(backend, machine, op.op_id, refusal(why));
        return;
    }
    // Its own localhost first: here that number may be another program's.
    if let BridgeOpKind::Navigate { url } = &op.kind {
        if ports::on_private_network(url) || ports::own_port(url).is_some() {
            let (backend, machine) = (backend.clone(), machine.to_string());
            crate::runtime::spawn(async move { navigate(&backend, &machine, op).await });
            return;
        }
    }
    hand_over(backend, machine, op);
}

/// Why a machine's operation does not reach the page.
fn refused(open: bool, allowed: bool, kind: &BridgeOpKind) -> Option<&'static str> {
    if !open {
        return Some("browser is not open");
    }
    if !allowed {
        return Some(
            "browser control is not armed: the user has not allowed this task's agent on this page",
        );
    }
    // The sign-ins here are the person's: a machine writes none.
    match kind {
        BridgeOpKind::Cookies { .. } => Some("cookies are not written from another machine"),
        BridgeOpKind::Record { .. } => Some(crate::browser_commands::recording::NOT_HERE),
        _ => None,
    }
}

/// To an address of the machine's: once its ports are here. When it cannot
/// be, the agent's page here ends, and its next open is on the machine.
async fn navigate(backend: &Arc<HttpBackend>, machine: &str, op: BridgeOp) {
    let BridgeOpKind::Navigate { url } = &op.kind else {
        return;
    };
    let Some((number, page)) = state().page_of(machine, op.token) else {
        return;
    };
    let ready = !ports::on_private_network(url)
        && bring(backend, machine, &page.workspace, url).await.is_ok();
    if ready {
        hand_over(backend, machine, op);
    } else {
        close(backend, number).await;
    }
}

fn hand_over(backend: &Arc<HttpBackend>, machine: &str, op: BridgeOp) {
    let theirs = op.op_id;
    let awaited = stream::awaited(&op.kind);
    let Some(ours) = state().ours(machine, op) else {
        return;
    };
    let number = ours.op_id;
    if !native_browser_bridge().hand_over(ours) && awaited {
        state().ops.remove(&number);
        answer_later(backend, machine, theirs, refusal("browser is not open"));
    }
}

fn refusal(why: &str) -> BridgeReply {
    BridgeReply {
        ok: false,
        raw: None,
        error: Some(why.to_string()),
    }
}

fn answer_later(backend: &Arc<HttpBackend>, machine: &str, op: u64, reply: BridgeReply) {
    let (backend, machine) = (backend.clone(), machine.to_string());
    crate::runtime::spawn(async move {
        answer(&backend, &machine, op, reply).await;
    });
}

async fn answer(backend: &Arc<HttpBackend>, machine: &str, op: u64, reply: BridgeReply) -> bool {
    let Ok(body) = serde_json::to_value(reply) else {
        return false;
    };
    machine_json(
        backend,
        machine,
        "POST",
        &format!("{PATH}/ops/{op}/reply"),
        Some(&body),
    )
    .await
    .is_ok_and(|answer| answer["delivered"] == true)
}

/// The native app's answer to a machine's operation.
pub(super) async fn reply(backend: &Arc<HttpBackend>, op: u64, reply: BridgeReply) -> bool {
    let asked = state().ops.remove(&op);
    match asked {
        Some((machine, theirs)) => answer(backend, &machine, theirs, reply).await,
        None => false,
    }
}

/// The page is gone from here: the machine hears, and its task's ports go
/// when it was the last.
async fn close(backend: &Arc<HttpBackend>, number: u64) -> bool {
    let (page, last) = {
        let mut state = state();
        let Some(page) = state.pages.remove(&number) else {
            return false;
        };
        let last = !state
            .pages
            .values()
            .any(|other| other.machine == page.machine && other.workspace == page.workspace);
        (page, last)
    };
    if last {
        ports::release(&page.machine, &page.workspace);
    }
    let path = format!("{PATH}/surface/{}/close", page.token);
    machine_json(backend, &page.machine, "POST", &path, Some(&json!({})))
        .await
        .is_ok()
}

/// The native app's Browser state: this computer's own, and each machine's
/// for the pages of its tasks.
pub(super) fn browser_of(backend: &Arc<HttpBackend>) -> Option<Arc<dyn DesktopBrowser>> {
    Some(Arc::new(Lending {
        own: backend.desktop_browser.get().cloned()?,
        backend: backend.clone(),
    }))
}

struct Lending {
    own: Arc<dyn DesktopBrowser>,
    backend: Arc<HttpBackend>,
}

impl Lending {
    /// Asks the page's machine; none for a page of this computer's tasks.
    fn there(
        &self,
        token: u64,
        path: &'static str,
        mut body: Value,
    ) -> Option<BrowserFuture<Value>> {
        if !is_lent(token) {
            return None;
        }
        let page = state().pages.get(&token).cloned();
        let backend = self.backend.clone();
        Some(Box::pin(async move {
            let page = page.ok_or("browser lifecycle is stale")?;
            body["workspaceId"] = json!(page.workspace);
            body["sessionId"] = json!(page.session);
            body["lifecycleToken"] = json!(page.token);
            let path = format!("{PATH}/{path}");
            machine_json(&backend, &page.machine, "POST", &path, Some(&body)).await
        }))
    }
}

impl DesktopBrowser for Lending {
    fn open(
        &self,
        workspace_id: String,
        session_id: Option<String>,
        url: String,
    ) -> BrowserFuture<u64> {
        let Some(machine) = lists().machine_of_task(&workspace_id) else {
            return self.own.open(workspace_id, session_id, url);
        };
        let backend = self.backend.clone();
        Box::pin(async move {
            let body = json!({
                "workspaceId": workspace_id,
                "sessionId": session_id,
                "url": url,
                "client": client(),
            });
            let path = format!("{PATH}/surface");
            let answer = machine_json(&backend, &machine, "POST", &path, Some(&body)).await?;
            let token = answer["lifecycleToken"]
                .as_u64()
                .ok_or("no lifecycle token")?;
            Ok(state().opened(Page {
                machine,
                token,
                workspace: workspace_id,
                session: session_id,
            }))
        })
    }

    fn report(&self, token: u64, report: PageReport) -> BrowserFuture<()> {
        if !is_lent(token) {
            return self.own.report(token, report);
        }
        let page = state().pages.get(&token).cloned();
        let backend = self.backend.clone();
        Box::pin(async move {
            let page = page.ok_or("browser lifecycle is stale")?;
            // A server of the task that started after its page (the API the
            // page calls) comes here on the next load.
            if let PageReport::Loading { url } = &report {
                if ports::own_port(url).is_some() {
                    let (backend, page, url) = (backend.clone(), page.clone(), url.clone());
                    crate::runtime::spawn(async move {
                        let _ = bring(&backend, &page.machine, &page.workspace, &url).await;
                    });
                }
            }
            let body = serde_json::to_value(&report).map_err(|error| error.to_string())?;
            let path = format!("{PATH}/surface/{}/report", page.token);
            machine_json(&backend, &page.machine, "POST", &path, Some(&body))
                .await
                .map(|_| ())
        })
    }

    fn close(&self, token: u64) -> BrowserFuture<()> {
        if !is_lent(token) {
            return self.own.close(token);
        }
        let backend = self.backend.clone();
        Box::pin(async move {
            close(&backend, token).await;
            Ok(())
        })
    }

    fn disconnected(&self) -> BrowserFuture<()> {
        let own = self.own.disconnected();
        let backend = self.backend.clone();
        Box::pin(async move {
            let pages: Vec<u64> = state().pages.keys().copied().collect();
            for page in pages {
                close(&backend, page).await;
            }
            own.await
        })
    }

    fn control(
        &self,
        workspace_id: String,
        session_id: Option<String>,
        token: u64,
        armed: Option<bool>,
    ) -> BrowserFuture<Value> {
        let Some(there) = self.there(token, "control", json!({ "armed": armed })) else {
            return self.own.control(workspace_id, session_id, token, armed);
        };
        let page = state().pages.get(&token).cloned();
        Box::pin(async move {
            // Off, it holds here even if the machine does not hear it.
            if let (Some(page), Some(false)) = (&page, armed) {
                permission().set(&page.machine, &page.workspace, false);
            }
            let status = there.await?;
            if let (Some(page), Some(true)) = (&page, armed) {
                permission().set(&page.machine, &page.workspace, true);
            }
            Ok(status)
        })
    }

    fn evidence_start(
        &self,
        workspace_id: String,
        session_id: Option<String>,
        token: u64,
    ) -> BrowserFuture<Value> {
        self.there(token, "evidence/start", json!({}))
            .unwrap_or_else(|| self.own.evidence_start(workspace_id, session_id, token))
    }

    fn evidence_read(
        &self,
        workspace_id: String,
        session_id: Option<String>,
        capture_id: String,
    ) -> BrowserFuture<Value> {
        let page = state()
            .pages
            .iter()
            .find(|(_, page)| page.workspace == workspace_id && page.session == session_id)
            .map(|(number, _)| *number);
        page.and_then(|page| self.there(page, "evidence/read", json!({ "captureId": capture_id })))
            .unwrap_or_else(|| {
                self.own
                    .evidence_read(workspace_id, session_id, capture_id.clone())
            })
    }

    fn audit(
        &self,
        workspace_id: String,
        session_id: Option<String>,
        token: u64,
        limit: usize,
    ) -> BrowserFuture<Value> {
        let Some(there) = self.there(token, "audit", json!({ "limit": limit })) else {
            return self.own.audit(workspace_id, session_id, token, limit);
        };
        Box::pin(async move { Ok(there.await?["records"].take()) })
    }

    fn open_requests(&self) -> Value {
        self.own.open_requests()
    }

    fn open_allow(
        &self,
        request_id: String,
        workspace_id: String,
        session_id: String,
    ) -> BrowserFuture<Value> {
        self.own.open_allow(request_id, workspace_id, session_id)
    }

    fn open_deny(
        &self,
        request_id: String,
        workspace_id: String,
        session_id: String,
    ) -> BrowserFuture<()> {
        self.own.open_deny(request_id, workspace_id, session_id)
    }

    fn open_ack(
        &self,
        request_id: String,
        workspace_id: String,
        session_id: String,
        token: u64,
    ) -> BrowserFuture<Value> {
        if !is_lent(token) {
            return self
                .own
                .open_ack(request_id, workspace_id, session_id, token);
        }
        let page = state().pages.get(&token).cloned();
        let backend = self.backend.clone();
        Box::pin(async move {
            let page = page.ok_or("browser lifecycle is stale")?;
            let id = request_id
                .strip_prefix(HERE)
                .ok_or("unknown request")
                .and_then(|id| plain_id(id).map_err(|_| "unknown request"))?;
            let body = json!({
                "workspaceId": page.workspace,
                "sessionId": session_id,
                "lifecycleToken": page.token,
            });
            let path = format!("{PATH}/opens/{id}/opened");
            machine_json(&backend, &page.machine, "POST", &path, Some(&body)).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(machine: &str, token: u64) -> Page {
        Page {
            machine: machine.into(),
            token,
            workspace: "w-1".into(),
            session: Some("s-1".into()),
        }
    }

    fn op(token: u64, kind: BridgeOpKind) -> BridgeOp {
        BridgeOp {
            op_id: 5,
            token,
            kind,
        }
    }

    #[test]
    fn two_machines_with_the_same_numbers_reach_their_own_pages() {
        let mut state = Pages::default();
        let (first, second) = (state.opened(page("m-1", 7)), state.opened(page("m-2", 7)));
        let ours = state.ours("m-2", op(7, BridgeOpKind::Snapshot)).unwrap();
        assert_eq!(ours.token, second);
        assert!(is_lent(ours.op_id) && is_lent(ours.token));
        assert_eq!(state.ops[&ours.op_id], ("m-2".to_string(), 5));
        // Nobody waits for a reload; another page is no page of this one.
        let ours = state.ours("m-1", op(7, BridgeOpKind::Reload)).unwrap();
        assert_eq!(ours.token, first);
        assert_eq!(state.ops.len(), 1);
        assert!(state.ours("m-1", op(8, BridgeOpKind::Snapshot)).is_none());
        assert!(state.ours("m-3", op(7, BridgeOpKind::Snapshot)).is_none());
        // The machine restarted and numbers from the start again.
        let again = state.opened(page("m-1", 7));
        let ours = state.ours("m-1", op(7, BridgeOpKind::Reload)).unwrap();
        assert_eq!(ours.token, again);
        assert!(!state.pages.contains_key(&first));
    }

    #[test]
    fn a_machine_reaches_only_an_allowed_page_and_writes_no_cookie() {
        let look = BridgeOpKind::Snapshot;
        assert_eq!(refused(true, true, &look), None);
        assert!(refused(false, false, &look).unwrap().contains("not open"));
        assert!(refused(true, false, &look).unwrap().contains("not armed"));
        let cookies = BridgeOpKind::Cookies {
            cookies: Vec::new(),
        };
        assert!(refused(true, true, &cookies).unwrap().contains("cookies"));
    }
}
