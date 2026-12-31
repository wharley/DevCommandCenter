//! The host's side of another computer's Browser panel: opening and
//! watching a task's tab, the person's acts on it, the page's news for the
//! panel (its picture, address, failures, file fields, downloads).

use std::time::Instant;

use serde_json::{json, Value};

use super::commands::Command;
use super::tabs::{conversation, Scope};
use super::{files, person, Host};
use crate::http_api::DesktopBrowser;
use crate::machine_browser::BrowserStep;

impl Host {
    pub(super) async fn command(&mut self, command: Command) {
        match command {
            Command::View {
                scope,
                url,
                fallback,
                size,
                reply,
            } => {
                let view = self.view(scope, url, fallback, size).await;
                self.say_watched();
                let _ = reply.send(view);
            }
            Command::Unview { id } => {
                self.leave(id);
                self.say_watched();
            }
            Command::Act { scope, acts, reply } => {
                let Some((cdp, session)) = self.page_of(&scope) else {
                    let _ = reply.send(Err("the page is closed".into()));
                    return;
                };
                if let Some(tab) = self.tabs.get_mut(&scope) {
                    tab.used = Instant::now();
                    if let Some(size) = person::resized(&acts) {
                        tab.size = size;
                    }
                }
                tokio::spawn(async move {
                    let _ = reply.send(person::apply(&cdp, &session, acts).await);
                });
            }
            Command::Files {
                scope,
                chooser,
                files,
                reply,
            } => {
                let Some((cdp, session)) = self.page_of(&scope) else {
                    let _ = reply.send(Err("the page is closed".into()));
                    return;
                };
                let home = self.home.clone();
                tokio::spawn(async move {
                    let stored =
                        tokio::task::spawn_blocking(move || files::store(&home, &files)).await;
                    let paths = match stored {
                        Ok(Ok(paths)) => paths,
                        _ => {
                            let _ = reply.send(Err("the files could not be saved here".into()));
                            return;
                        }
                    };
                    let paths: Vec<String> = paths
                        .iter()
                        .map(|path| path.to_string_lossy().into_owned())
                        .collect();
                    let set = cdp
                        .call(
                            "DOM.setFileInputFiles",
                            json!({ "files": paths, "backendNodeId": chooser }),
                            Some(&session),
                        )
                        .await;
                    let _ = reply.send(set.map(|_| ()).map_err(|error| error.to_string()));
                });
            }
            Command::Control {
                scope,
                armed,
                reply,
            } => {
                let Some(token) = self.tabs.get_mut(&scope).and_then(|tab| tab.token) else {
                    let _ = reply.send(Err("the page is closed".into()));
                    return;
                };
                let desktop = self.desktop.clone();
                tokio::spawn(async move {
                    let (workspace, session) = scope;
                    let _ = reply.send(
                        desktop
                            .control(workspace, Some(session), token, armed)
                            .await,
                    );
                });
            }
            Command::Phone(step) => self.phone(step).await,
            Command::Title { scope, title } => self.views.title(&scope, title),
            Command::Download { id, reply } => {
                let _ = reply.send(self.downloads.file(&self.home, &id));
            }
        }
    }

    /// A watcher left; with no other, the tab stops drawing its picture.
    pub(super) fn leave(&mut self, id: u64) {
        let Some(scope) = self.views.detach(id) else {
            return;
        };
        if let Some((cdp, session)) = self.page_of(&scope) {
            tokio::spawn(async move { person::unwatch(&cdp, &session).await });
        }
    }

    /// Which pages a person is seeing: a test being recorded is not one.
    pub(super) fn say_watched(&self) {
        let recorders: Vec<u64> = self.recorders.values().map(|one| one.view).collect();
        crate::browser_lend::place::set_watched(self.views.seen_by_others_than(&recorders));
    }

    /// The panel's start: the tab (opened, sized to the panel), watched.
    async fn view(
        &mut self,
        scope: Scope,
        url: Option<String>,
        fallback: Option<String>,
        size: (u32, u32),
    ) -> Result<super::views::Watching, Value> {
        if let Some(message) = self.unavailable() {
            let step = match crate::machine_browser::shown(None) {
                Some(BrowserStep::NeedsAdmin) => "needsAdmin",
                Some(BrowserStep::Waiting | BrowserStep::Installing { .. }) => "installing",
                _ => "missing",
            };
            return Err(json!({ "step": step, "message": message }));
        }
        let failed = |message: String| json!({ "step": "failed", "message": message });
        self.ensure_running().await.map_err(failed)?;
        self.ensure_tab(&scope).await.map_err(failed)?;
        let (cdp, session) = self
            .page_of(&scope)
            .ok_or_else(|| failed("browser is not open".into()))?;
        // On its way to a page an agent opened: nothing else goes there.
        let mut heading = None;
        if let Some(tab) = self.tabs.get_mut(&scope) {
            tab.used = Instant::now();
            heading = tab.heading.clone();
        }
        let blank = heading.is_none()
            && self
                .urls
                .get(&session)
                .is_none_or(|shown| shown.is_empty() || shown == "about:blank");
        let url = url.or(fallback.filter(|_| blank));
        // The panel's page is the task's Browser, as the Mac's is once
        // shown: the agent may use it when the person arms its control.
        if self
            .tabs
            .get_mut(&scope)
            .is_some_and(|tab| tab.token.is_none())
        {
            let shown = url
                .as_deref()
                .map(person::address)
                .or_else(|| self.urls.get(&session).cloned())
                .unwrap_or_else(|| "about:blank".into());
            let token = self
                .desktop
                .open(scope.0.clone(), conversation(&scope), shown)
                .await
                .map_err(failed)?;
            if let Some(tab) = self.tabs.get_mut(&scope) {
                tab.token = Some(token);
            }
            crate::browser_lend::borrowed::borrowed().opened_here(scope.clone());
        }
        let watching = self.views.attach(scope.clone());
        let (width, height) = person::size(size.0, size.1);
        if let Some(tab) = self.tabs.get_mut(&scope) {
            tab.size = (width, height);
        }
        person::fit(&cdp, &session, width, height).await;
        if let Some(url) = url {
            let _ = cdp
                .call(
                    "Page.navigate",
                    json!({ "url": person::address(&url) }),
                    Some(&session),
                )
                .await;
        } else if let Some(url) = heading {
            self.views
                .send(&scope, "page", json!({ "url": url, "loading": true }));
        } else if let Some(url) = self.urls.get(&session).filter(|url| !url.is_empty()) {
            self.views
                .send(&scope, "page", json!({ "url": url, "loading": false }));
        }
        for offer in self.downloads.recent(&scope) {
            self.views.send(&scope, "download", offer);
        }
        Ok(watching)
    }

    /// The task's page, to act on it away from the host's loop.
    pub(super) fn page_of(
        &mut self,
        scope: &Scope,
    ) -> Option<(std::sync::Arc<super::pipe::PipeCdp>, String)> {
        let cdp = self.running.as_ref()?.cdp.clone();
        let session = self.tabs.get_mut(scope)?.session.clone();
        Some((cdp, session))
    }

    /// One of a tab's events, for whoever watches it. `true` when it was
    /// only theirs (a picture).
    pub(super) fn watched_event(&mut self, scope: &Scope, event: &Value) -> bool {
        let params = &event["params"];
        match event["method"].as_str().unwrap_or_default() {
            "Page.screencastFrame" => {
                // Taken at once: an unwatched picture is dropped, never queued.
                if let Some(running) = &self.running {
                    let cdp = running.cdp.clone();
                    let session = event["sessionId"].as_str().unwrap_or_default().to_string();
                    let ack = params["sessionId"].clone();
                    tokio::spawn(async move {
                        let _ = cdp
                            .call(
                                "Page.screencastFrameAck",
                                json!({ "sessionId": ack }),
                                Some(&session),
                            )
                            .await;
                    });
                }
                let metadata = &params["metadata"];
                self.views.frame(
                    scope,
                    json!({
                        "data": params["data"],
                        "width": metadata["deviceWidth"],
                        "height": metadata["deviceHeight"],
                    }),
                );
                true
            }
            "Page.fileChooserOpened" => {
                self.views.send(
                    scope,
                    "fileChooser",
                    json!({
                        "id": params["backendNodeId"],
                        "multiple": params["mode"].as_str() == Some("selectMultiple"),
                    }),
                );
                true
            }
            _ => false,
        }
    }

    /// What the page reports, as the panel shows it.
    /// A load that failed, said after its "loading" (the same commit
    /// reports both, and a new load clears the panel's notice).
    pub(super) fn watched_failure(&self, scope: &Scope, target: &str, event: &Value) {
        let frame = &event["params"]["frame"];
        if event["method"].as_str() == Some("Page.frameNavigated")
            && frame["id"].as_str() == Some(target)
            && frame.get("parentId").is_none()
        {
            if let Some(url) = frame["unreachableUrl"].as_str() {
                self.views.send(scope, "failed", json!({ "url": url }));
            }
        }
    }

    pub(super) fn watched_report(&self, scope: &Scope, report: &crate::http_api::PageReport) {
        use crate::http_api::PageReport;
        let data = match report {
            PageReport::Loading { url } => json!({ "url": url, "loading": true }),
            PageReport::Loaded { url } => json!({ "url": url, "loading": false }),
            PageReport::Url { url } => json!({ "url": url }),
            PageReport::Title { title } => json!({ "title": title }),
            _ => return,
        };
        self.views.send(scope, "page", data);
    }

    /// The browser's own download news (not a tab's).
    pub(super) fn download_event(&mut self, event: &Value) {
        let params = &event["params"];
        let id = params["guid"].as_str().unwrap_or_default();
        match event["method"].as_str().unwrap_or_default() {
            "Browser.downloadWillBegin" => {
                let frame = params["frameId"].as_str().unwrap_or_default();
                let scope = self.tabs.scope_of_target(frame);
                let name = params["suggestedFilename"].as_str().unwrap_or_default();
                self.downloads.begin(id, scope, name);
            }
            "Browser.downloadProgress" => {
                let state = params["state"].as_str().unwrap_or_default();
                let bytes = params["receivedBytes"].as_f64().unwrap_or(0.0) as u64;
                if let Some((scope, offer)) = self.downloads.progress(id, state, bytes) {
                    self.views.send(&scope, "download", offer);
                }
            }
            _ => {}
        }
    }

    /// While a panel watches a tab, it is in use.
    /// A watched tab stays open, and its title is read again: Chrome says
    /// nothing when a page sets `document.title`.
    pub(super) fn keep_watched(&mut self) {
        let now = Instant::now();
        let cdp = self.running.as_ref().map(|running| running.cdp.clone());
        for scope in self.views.scopes() {
            let Some(tab) = self.tabs.get_mut(&scope) else {
                continue;
            };
            tab.used = now;
            let (Some(cdp), target) = (cdp.clone(), tab.target_id.clone()) else {
                continue;
            };
            tokio::spawn(async move {
                let info = cdp
                    .call("Target.getTargetInfo", json!({ "targetId": target }), None)
                    .await;
                if let Some(title) = info
                    .ok()
                    .and_then(|info| super::page::title(&info["targetInfo"]))
                {
                    super::commands::send(Command::Title { scope, title });
                }
            });
        }
    }
}
