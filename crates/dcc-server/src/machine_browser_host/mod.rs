//! The Browser of a task that runs on this machine (a VPS's `dcc serve`):
//! the pinned headless shell, driven over its own pipe, stands where the
//! Mac's WebKit page stands. It answers the agents' page operations on the
//! bridge (`native_browser_bridge`) and opens what the person allowed — on
//! a phone, or already for the task (Full access, or allowed before) — by
//! listening for the opens like the native app does
//! (`native_browser_opens`). Approvals, lifecycle, audit and evidence stay
//! the desktop's own (`HostBrowser`). When the browser cannot run here the
//! agent hears why at once. While DCC is open on a paired computer the
//! pages open there instead (`browser_lend`): here stay the tests, and what
//! cannot open there.

mod commands;
mod files;
mod launch;
mod page;
mod person;
pub mod phone;
mod pipe;
mod recording;
mod reports;
pub mod stream;
mod tabs;
mod views;
mod watch;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::AsyncReadExt;
use tokio::process::Child;
use tokio::sync::{broadcast, mpsc};

use crate::browser_lend::borrowed::{borrowed, dropped, Holder};
use crate::host::browser::HostBrowser;
use crate::http_api::{
    native_browser_bridge, native_browser_opens, BridgeOp, BridgeOpKind, BridgeReply,
    DesktopBrowser,
};
use crate::machine_browser::{self, BrowserStep};
use tabs::{Scope, Tab, Tabs};

pub use commands::{ask, Command};
pub use person::Act;
pub use views::Watching;

/// The most a request carries of the person's files, either way.
pub fn files_limit() -> usize {
    files::MAX_BYTES
}

const TICK: Duration = Duration::from_millis(500);
const START_TIMEOUT: Duration = Duration::from_secs(15);
/// What is kept of the browser's own output, to say why it did not start.
const STDERR_KEPT: usize = 8 * 1024;

/// Starts it for the life of the server. Only on Linux, outside the plugin.
pub fn start(host: HostBrowser) {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return;
    };
    crate::browser_lend::place::set_hosts_pages();
    tokio::spawn(Host::new(host, home).run());
}

/// An open request as the broker shows it.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    request_id: String,
    workspace_id: String,
    session_id: String,
    url: String,
    #[serde(default)]
    preapproved: bool,
    #[serde(default)]
    test_profile: Option<String>,
}

struct Running {
    child: Child,
    cdp: Arc<pipe::PipeCdp>,
    events: mpsc::UnboundedReceiver<pipe::Event>,
    identity: Option<Value>,
}

struct Host {
    desktop: HostBrowser,
    reports: reports::Reports,
    home: PathBuf,
    running: Option<Running>,
    tabs: Tabs,
    /// Each tab's main-frame address so far, by DevTools session.
    urls: HashMap<String, String>,
    /// Tabs a page opened (`target="_blank"`, `window.open`): their page.
    popups: HashMap<String, Scope>,
    /// Another computer's Browser panels watching a tab.
    views: views::Views,
    downloads: files::Downloads,
    /// The tests being recorded, by their tab.
    recorders: HashMap<Scope, recording::Recorder>,
    /// The pages a phone shows, for a test that waits (`test_page`).
    phones: HashMap<Scope, phone::OnPhone>,
}

impl Host {
    fn new(desktop: HostBrowser, home: PathBuf) -> Self {
        Self {
            reports: reports::Reports::new(desktop.clone()),
            desktop,
            home,
            running: None,
            tabs: Tabs::default(),
            urls: HashMap::new(),
            popups: HashMap::new(),
            views: views::Views::default(),
            downloads: files::Downloads::default(),
            recorders: HashMap::new(),
            phones: HashMap::new(),
        }
    }

    async fn run(mut self) {
        let mut ops = native_browser_bridge().subscribe();
        let mut approved = native_browser_opens().subscribe();
        let mut commands = commands::channel();
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                op = ops.recv() => match op {
                    Ok(op) => self.op(op),
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return,
                },
                request = approved.recv() => match request {
                    Ok(request) => {
                        if let Ok(request) = serde_json::from_value::<Request>(request) {
                            self.open(request).await;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return,
                },
                event = next_event(&mut self.running) => match event {
                    Some(event) => self.event(event),
                    None => self.browser_gone().await,
                },
                command = commands.recv() => {
                    if let Some(command) = command {
                        self.command(command).await;
                    }
                }
                _ = tick.tick() => self.tick().await,
            }
        }
    }

    /// Why a page cannot open here now, worded for the agent.
    fn unavailable(&self) -> Option<String> {
        let step = machine_browser::shown(None)?;
        let fix = |button: &str| {
            format!(
                "Ask the person to click \"{button}\" on the browser row of Máquinas › Preparar a máquina, then open the page again"
            )
        };
        match step {
            BrowserStep::Ready => None,
            BrowserStep::NeedsAdmin => Some(format!(
                "This machine's browser is not allowed to run in its sandbox yet. {}",
                fix("Liberar")
            )),
            BrowserStep::Waiting | BrowserStep::Installing { .. } => Some(
                "This machine's browser is still being installed; open the page again in a minute"
                    .to_string(),
            ),
            BrowserStep::Missing | BrowserStep::Failed { .. } => Some(format!(
                "This machine's browser is not installed. {}",
                fix("Instalar")
            )),
        }
    }

    /// An agent's operation on its page, run beside the others.
    fn op(&mut self, op: BridgeOp) {
        // A page on the person's computer: its connection carries it.
        match borrowed().holder(op.token) {
            Holder::Here(_) => return,
            Holder::Away => {
                native_browser_bridge().reply(op.op_id, dropped());
                return;
            }
            Holder::None => {}
        }
        match op.kind {
            BridgeOpKind::Record { test, step } => {
                return self.record(op.op_id, op.token, test, step);
            }
            BridgeOpKind::SigningIn { ref name } => self.signing_in(op.token, name.clone()),
            _ => {}
        }
        let cdp = self.running.as_ref().map(|running| running.cdp.clone());
        let (Some(tab), Some(cdp)) = (self.tabs.by_token(op.token), cdp) else {
            native_browser_bridge().reply(
                op.op_id,
                BridgeReply {
                    ok: false,
                    raw: None,
                    error: Some("browser is not open".into()),
                },
            );
            return;
        };
        tab.used = Instant::now();
        let session = tab.session.clone();
        let desktop = self.desktop.clone();
        tokio::spawn(async move {
            let reads = matches!(op.kind, BridgeOpKind::Eval { .. });
            if let Some(answer) = page::run(&cdp, &session, op.kind).await {
                // The agent reads the page with its title as it is now: the
                // browser does not say when a page names itself.
                if reads && answer.is_ok() {
                    if let Some(title) = page::read_title(&cdp, &session).await {
                        let title = crate::http_api::PageReport::Title { title };
                        let _ = desktop.report(op.token, title).await;
                    }
                }
                let reply = match answer {
                    Ok(raw) => BridgeReply {
                        ok: true,
                        raw: Some(raw),
                        error: None,
                    },
                    Err(error) => BridgeReply {
                        ok: false,
                        raw: None,
                        error: Some(error),
                    },
                };
                native_browser_bridge().reply(op.op_id, reply);
            }
        });
    }

    /// Opens an allowed request on the task's tab and confirms it with the
    /// page's lifecycle token; the agent hears why if it cannot.
    async fn open(&mut self, request: Request) {
        let broker = self.desktop.broker.clone();
        if let Some(why) = self.unavailable() {
            broker.fail(&request.request_id, &why);
            return;
        }
        if let Err(why) = self.ensure_running().await {
            broker.fail(&request.request_id, &why);
            return;
        }
        let scope: Scope = (request.workspace_id.clone(), request.session_id.clone());
        if let Err(why) = self.ensure_tab(&scope).await {
            broker.fail(&request.request_id, &why);
            return;
        }
        let token = match self
            .desktop
            .open(
                request.workspace_id.clone(),
                Some(request.session_id.clone()),
                request.url.clone(),
            )
            .await
        {
            Ok(token) => token,
            Err(why) => {
                broker.fail(&request.request_id, &why);
                return;
            }
        };
        let Some(tab) = self.tabs.get_mut(&scope) else {
            return;
        };
        tab.token = Some(token);
        borrowed().opened_here(scope.clone());
        if request.test_profile.is_some() {
            borrowed().stays_here(scope.clone(), crate::browser_lend::place::TEST.into());
        }
        tab.used = Instant::now();
        let session = tab.session.clone();
        // A panel that comes to watch right now finds the page it is going
        // to, and does not send the tab anywhere else.
        tab.heading = Some(request.url.clone());
        native_browser_opens().shown(json!({
            "requestId": request.request_id,
            "workspaceId": request.workspace_id,
            "sessionId": request.session_id,
            "url": request.url,
            "testProfile": request.test_profile.clone().unwrap_or_default(),
        }));
        // Its load comes back as events; a slow server holds no other task.
        if let Some(cdp) = self.running.as_ref().map(|running| running.cdp.clone()) {
            let url = request.url.clone();
            tokio::spawn(async move {
                let _ = page::navigate(&cdp, &session, &url).await;
            });
        }
        if let Err(error) = self
            .desktop
            .open_ack(
                request.request_id,
                request.workspace_id,
                request.session_id,
                token,
            )
            .await
        {
            eprintln!("[DCC][machine-browser] open not confirmed: {error}");
        }
    }

    async fn ensure_running(&mut self) -> Result<(), String> {
        if self
            .running
            .as_ref()
            .is_some_and(|running| !running.cdp.is_closed())
        {
            return Ok(());
        }
        if self.running.is_some() {
            self.browser_gone().await;
        }
        let executable = launch::executable(&self.home)
            .ok_or("This machine's processor has no browser for DCC to run")?;
        let _ = std::fs::create_dir_all(launch::profile(&self.home));
        files::reset(&self.home);
        self.downloads.clear();
        let mut launched = pipe::launch(&executable, &launch::args(&self.home))
            .map_err(|error| format!("This machine's browser could not start: {error}"))?;
        let output = Arc::new(Mutex::new(String::new()));
        if let Some(mut stderr) = launched.child.stderr.take() {
            let kept = output.clone();
            // Read to the end, or the browser stops on a full pipe.
            tokio::spawn(async move {
                let mut chunk = [0u8; 4096];
                while let Ok(read) = stderr.read(&mut chunk).await {
                    if read == 0 {
                        break;
                    }
                    if let Ok(mut kept) = kept.lock() {
                        kept.push_str(&String::from_utf8_lossy(&chunk[..read]));
                        if kept.len() > STDERR_KEPT {
                            let cut = kept.len() - STDERR_KEPT;
                            let cut = (cut..kept.len())
                                .find(|index| kept.is_char_boundary(*index))
                                .unwrap_or(kept.len());
                            kept.drain(..cut);
                        }
                    }
                }
            });
        }
        let version = launched
            .cdp
            .call_with("Browser.getVersion", json!({}), None, START_TIMEOUT)
            .await;
        let version = match version {
            Ok(version) => version,
            Err(_) => {
                let _ = launched.child.kill().await;
                // SAFETY: plain libc call.
                let root = unsafe { libc::geteuid() } == 0;
                let output = output.lock().map(|text| text.clone()).unwrap_or_default();
                return Err(format!(
                    "This machine's browser could not start: {}",
                    crate::machine_browser_install::why_not(&output, root)
                ));
            }
        };
        let cdp = Arc::new(launched.cdp);
        // Titles, and the tabs a page opens.
        let _ = cdp
            .call(
                "Target.setDiscoverTargets",
                json!({ "discover": true }),
                None,
            )
            .await;
        // A page may call the task's own localhost, as WebKit lets it.
        let _ = cdp
            .call(
                "Browser.grantPermissions",
                json!({ "permissions": ["loopbackNetwork"] }),
                None,
            )
            .await;
        // Downloads stay here, named by their id, until the person saves one.
        let _ = cdp
            .call(
                "Browser.setDownloadBehavior",
                json!({
                    "behavior": "allowAndName",
                    "downloadPath": files::downloads(&self.home),
                    "eventsEnabled": true,
                }),
                None,
            )
            .await;
        let release = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
        self.running = Some(Running {
            child: launched.child,
            cdp,
            events: launched.events,
            identity: launch::identity(&version, std::env::consts::ARCH, release.trim()),
        });
        Ok(())
    }

    /// The task's tab, made (a place freed first) if it has none.
    async fn ensure_tab(&mut self, scope: &Scope) -> Result<(), String> {
        if self.tabs.get_mut(scope).is_some() {
            return Ok(());
        }
        if let Some(oldest) = self.tabs.to_reclaim() {
            self.close_tab(&oldest).await;
        }
        let running = self.running.as_ref().ok_or("browser is not open")?;
        let (target, session) = page::create(&running.cdp, running.identity.as_ref())
            .await
            .map_err(|error| format!("This machine's browser could not open a tab: {error}"))?;
        self.tabs.insert(
            scope.clone(),
            Tab {
                target_id: target,
                session,
                token: None,
                heading: None,
                size: launch::VIEWPORT,
                used: Instant::now(),
            },
        );
        Ok(())
    }

    /// Closes the task's tab and its Browser with it.
    async fn close_tab(&mut self, scope: &Scope) {
        let Some(tab) = self.tabs.remove(scope, Instant::now()) else {
            return;
        };
        borrowed().closed_here(scope);
        self.stop_recording(scope);
        self.views.closed(scope);
        self.urls.remove(&tab.session);
        self.popups.retain(|_, opener| opener != scope);
        if let Some(running) = &self.running {
            page::close(&running.cdp, &tab.target_id).await;
        }
        if let Some(token) = tab.token {
            let _ = self.desktop.close(token).await;
        }
    }

    /// The browser ended (it crashed, or was closed when idle): every task's
    /// Browser with it.
    async fn browser_gone(&mut self) {
        if let Some(mut running) = self.running.take() {
            let _ = running.child.kill().await;
        }
        self.urls.clear();
        self.popups.clear();
        for scope in self.views.scopes() {
            self.stop_recording(&scope);
            self.views.closed(&scope);
        }
        borrowed().all_closed_here();
        for tab in self.tabs.drain(Instant::now()) {
            if let Some(token) = tab.token {
                let _ = self.desktop.close(token).await;
            }
        }
    }

    async fn tick(&mut self) {
        let now = Instant::now();
        // The person's own computer first, while DCC is open there.
        crate::browser_lend::placement::offer_waiting(&self.desktop.broker);
        // What waits for the person: answered now when it cannot open here,
        // opened at once when the task needs no prompt.
        if let Ok(requests) = serde_json::from_value::<Vec<Request>>(self.desktop.open_requests()) {
            let why = self.unavailable();
            for request in requests {
                if let Some(why) = &why {
                    self.desktop.broker.fail(&request.request_id, why);
                } else if request.preapproved
                    && self
                        .desktop
                        .open_allow(
                            request.request_id.clone(),
                            request.workspace_id.clone(),
                            request.session_id.clone(),
                        )
                        .await
                        .is_ok()
                {
                    self.open(request).await;
                }
            }
        }
        self.keep_watched();
        for scope in self.tabs.idle(now) {
            self.close_tab(&scope).await;
        }
        if let Some(running) = &mut self.running {
            let exited = matches!(running.child.try_wait(), Ok(Some(_)));
            if exited || running.cdp.is_closed() {
                self.browser_gone().await;
            } else if self.tabs.browser_idle(now) {
                let _ = running.cdp.call("Browser.close", json!({}), None).await;
                self.browser_gone().await;
            }
        }
    }

    /// One of the browser's events.
    fn event(&mut self, event: Value) {
        let Some(running) = &self.running else {
            return;
        };
        let cdp = running.cdp.clone();
        let method = event["method"].as_str().unwrap_or_default();
        if let Some(session) = event["sessionId"].as_str() {
            let Some(scope) = self.tabs.scope_of_session(session) else {
                return;
            };
            let Some(tab) = self.tabs.get_mut(&scope) else {
                return;
            };
            let (target, session, token) = (tab.target_id.clone(), session.to_string(), tab.token);
            if self.watched_event(&scope, &event) {
                return;
            }
            if method == "Page.javascriptDialogOpening" {
                let answer = page::dialog_answer(&event);
                tokio::spawn(async move {
                    let _ = cdp
                        .call("Page.handleJavaScriptDialog", answer, Some(&session))
                        .await;
                });
                return;
            }
            let url = self.urls.entry(session.clone()).or_default();
            let Some(report) = page::report(&event, &target, url) else {
                return;
            };
            if url != "about:blank" {
                if let Some(tab) = self.tabs.get_mut(&scope) {
                    tab.heading = None;
                }
            }
            self.watched_report(&scope, &report);
            self.watched_failure(&scope, &target, &event);
            if let Some(token) = token {
                self.reports.send(token, report);
            }
            return;
        }
        if method.starts_with("Browser.download") {
            self.download_event(&event);
            return;
        }
        let info = &event["params"]["targetInfo"];
        let target = info["targetId"].as_str().unwrap_or_default().to_string();
        match method {
            "Target.targetCreated" | "Target.targetInfoChanged" => {
                if let Some(opener) = info["openerId"]
                    .as_str()
                    .and_then(|id| self.tabs.scope_of_target(id))
                {
                    if info["type"].as_str() == Some("page") {
                        self.popups.insert(target.clone(), opener);
                    }
                }
                if let Some(opener) = self.popups.get(&target).cloned() {
                    // A page's new tab opens in its own tab, as on the Mac.
                    let url = info["url"].as_str().unwrap_or_default().to_string();
                    if url.is_empty() || url == "about:blank" {
                        return;
                    }
                    self.popups.remove(&target);
                    let session = self.tabs.get_mut(&opener).map(|tab| tab.session.clone());
                    tokio::spawn(async move {
                        if let Some(session) = session {
                            let _ = page::navigate(&cdp, &session, &url).await;
                        }
                        page::close(&cdp, &target).await;
                    });
                    return;
                }
                let Some(scope) = self.tabs.scope_of_target(&target) else {
                    return;
                };
                let token = self.tabs.get_mut(&scope).and_then(|tab| tab.token);
                let Some(title) = page::title(info) else {
                    return;
                };
                let report = crate::http_api::PageReport::Title { title };
                self.watched_report(&scope, &report);
                if let Some(token) = token {
                    self.reports.send(token, report);
                }
            }
            "Target.targetDestroyed" | "Target.targetCrashed" => {
                let target = event["params"]["targetId"].as_str().unwrap_or_default();
                self.popups.remove(target);
                if let Some(scope) = self.tabs.scope_of_target(target) {
                    // The page is gone: its Browser closes, a new open makes another.
                    self.stop_recording(&scope);
                    self.views.closed(&scope);
                    borrowed().closed_here(&scope);
                    if let Some(tab) = self.tabs.remove(&scope, Instant::now()) {
                        self.urls.remove(&tab.session);
                        if let Some(token) = tab.token {
                            let desktop = self.desktop.clone();
                            tokio::spawn(async move {
                                let _ = desktop.close(token).await;
                            });
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// The browser's next event; never, while it is not running. `None` when
/// its pipe closed.
async fn next_event(running: &mut Option<Running>) -> Option<pipe::Event> {
    match running {
        Some(running) => running.events.recv().await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http_api::PageReport;
    use tokio::io::AsyncWriteExt;

    /// A click names the title; Enter on the focused button clicks it again
    /// after its keydown, so the click leaves a title it set alone.
    const PAGE: &str = "<title>Antes</title><button style='position:fixed;inset:0' \
        onclick=\"if(document.title==='Antes')document.title='Clicou'\">ok</button>\
        <script>addEventListener('keydown',e=>{if(e.key==='Enter')document.title='Enter'})</script>";

    /// A task's page on 127.0.0.1, as a dev server serves it.
    async fn local_page() -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut request = [0u8; 2048];
                let _ = socket.read(&mut request).await;
                let answer = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{PAGE}",
                    PAGE.len()
                );
                let _ = socket.write_all(answer.as_bytes()).await;
            }
        });
        format!("http://127.0.0.1:{port}/")
    }

    async fn until_loaded(
        events: &mut mpsc::UnboundedReceiver<pipe::Event>,
        target: &str,
    ) -> Vec<PageReport> {
        let mut url = String::new();
        let mut seen = Vec::new();
        while let Ok(Some(event)) =
            tokio::time::timeout(Duration::from_secs(10), events.recv()).await
        {
            if let Some(report) = page::report(&event, target, &mut url) {
                let loaded = matches!(report, PageReport::Loaded { .. });
                seen.push(report);
                if loaded {
                    break;
                }
            }
        }
        seen
    }

    async fn title(cdp: &pipe::PipeCdp, session: &str) -> String {
        page::read_title(cdp, session).await.unwrap()
    }

    /// Run on the machine itself, once "Preparar a máquina" installed it:
    /// `dcc-server-<hash> --ignored machine_browser_host`.
    #[tokio::test]
    #[ignore = "needs this machine's browser, installed by Preparar a máquina"]
    async fn the_real_browser_answers_every_operation_on_a_local_page() {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap());
        let scratch = tempfile::tempdir().unwrap();
        let executable = launch::executable(&home).unwrap();
        let mut launched = pipe::launch(&executable, &launch::args(scratch.path())).unwrap();
        let cdp = &launched.cdp;
        let version = cdp
            .call("Browser.getVersion", json!({}), None)
            .await
            .unwrap();
        let identity = launch::identity(&version, std::env::consts::ARCH, "");
        let (target, session) = page::create(cdp, identity.as_ref()).await.unwrap();
        let url = local_page().await;
        page::navigate(cdp, &session, &url).await.unwrap();
        let reports = until_loaded(&mut launched.events, &target).await;
        assert_eq!(
            reports,
            vec![
                PageReport::Loading { url: url.clone() },
                PageReport::Loaded { url: url.clone() }
            ]
        );
        assert_eq!(title(cdp, &session).await, "Antes");
        let agent: String = serde_json::from_str(
            &page::run(
                cdp,
                &session,
                BridgeOpKind::Eval {
                    script: "navigator.userAgent".into(),
                },
            )
            .await
            .unwrap()
            .unwrap(),
        )
        .unwrap();
        assert!(
            agent.contains("Chrome/") && !agent.contains("Headless"),
            "{agent}"
        );
        assert_eq!(
            page::run(cdp, &session, BridgeOpKind::Click { x: 0.5, y: 0.5 }).await,
            Some(Ok("true".into()))
        );
        assert_eq!(title(cdp, &session).await, "Clicou");
        assert_eq!(
            page::run(
                cdp,
                &session,
                BridgeOpKind::Press {
                    key: "Enter".into()
                }
            )
            .await,
            Some(Ok("true".into()))
        );
        assert_eq!(title(cdp, &session).await, "Enter");
        let shot = page::run(cdp, &session, BridgeOpKind::Snapshot)
            .await
            .unwrap()
            .unwrap();
        let png = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, shot).unwrap();
        assert_eq!(&png[1..4], b"PNG");
        // 1280×800, as the agents read it.
        assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 1280);
        assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 800);
        // Sandboxed: its renderers live in their own namespaces.
        let pid = launched.child.id().unwrap();
        let ours = std::fs::read_link(format!("/proc/{pid}/ns/user")).unwrap();
        let sandboxed = descendants(pid).into_iter().any(|child| {
            std::fs::read_to_string(format!("/proc/{child}/cmdline"))
                .is_ok_and(|line| line.contains("--type=renderer"))
                && std::fs::read_link(format!("/proc/{child}/ns/user")).is_ok_and(|ns| ns != ours)
        });
        assert!(sandboxed, "a renderer outside the sandbox");
        page::close(cdp, &target).await;
        let _ = cdp.call("Browser.close", json!({}), None).await;
        let ended = tokio::time::timeout(Duration::from_secs(10), launched.child.wait()).await;
        assert!(ended.is_ok(), "the browser did not end");
    }

    fn descendants(root: u32) -> Vec<u32> {
        let parent = |pid: u32| {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            stat.rsplit(')')
                .next()?
                .split_whitespace()
                .nth(1)?
                .parse::<u32>()
                .ok()
        };
        let all: Vec<u32> = std::fs::read_dir("/proc")
            .unwrap()
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok()?.parse().ok())
            .collect();
        let mut found = vec![root];
        loop {
            let more: Vec<u32> = all
                .iter()
                .copied()
                .filter(|pid| {
                    !found.contains(pid) && parent(*pid).is_some_and(|p| found.contains(&p))
                })
                .collect();
            if more.is_empty() {
                return found;
            }
            found.extend(more);
        }
    }
}
