//! "Entrar em todos" (and one row's "Entrar") on a machine's Conectores:
//! each connector there asking for its sign-in, one after the other, in
//! this Mac's browser (`docs/mockups/conectores-na-maquina.html`, screen 2,
//! local). A sign-in is the machine's own (its tokens renew there, apart
//! from this Mac's), but the OAuth app the person registered here (Slack's
//! Client ID and Secret) goes along, so nothing is typed again and no
//! second app is made. "Pular" leaves one for later, "Parar" ends the run;
//! what signed in stays.

use gpui::Context;

use super::super::Settings;
use crate::data::connectors::{Finish, Integration, Start, Status, View};
use crate::data::desktop_api::DesktopApi;
use crate::i18n::{Args, Translate};
use crate::ui::Toaster;

/// A connector of the machine to sign in to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::screens::settings) struct ToSignIn {
    pub id: String,
    pub name: String,
    /// The same connector on this Mac (same address), whose app goes along.
    pub mac_id: Option<String>,
}

/// The run on the screen: who is done, who now, who waits.
#[derive(Default)]
pub(in crate::screens::settings) struct Run {
    pub queue: Vec<ToSignIn>,
    /// Signed in during this run: "Pronto".
    pub done: Vec<String>,
    /// Left by "Pular", or that did not sign in.
    pub passed: Vec<String>,
    pub now: Option<String>,
    /// The machine's sign-in waiting in the browser, for "Pular"/"Parar".
    pub login: Option<String>,
    pub stopped: bool,
}

/// Where a row stands in the run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InRun {
    Done,
    Now,
    Queued,
}

impl Run {
    pub(super) fn of(&self, id: &str) -> Option<InRun> {
        let id = id.to_string();
        if self.done.contains(&id) {
            Some(InRun::Done)
        } else if self.now.as_ref() == Some(&id) {
            Some(InRun::Now)
        } else if self.passed.contains(&id) || !self.queue.iter().any(|item| item.id == id) {
            None
        } else {
            Some(InRun::Queued)
        }
    }

    pub(super) fn now_name(&self) -> Option<&str> {
        let now = self.now.as_deref()?;
        self.queue
            .iter()
            .find(|item| item.id == now)
            .map(|item| item.name.as_str())
    }
}

/// The machine's connectors asking for a sign-in, with this Mac's twin.
pub(super) fn to_sign_in(machine: &[Integration], mac: &[Integration]) -> Vec<ToSignIn> {
    machine
        .iter()
        .map(View::of)
        .filter(|view| view.status == Status::NeedsAuth && view.remote)
        .map(|view| ToSignIn {
            id: view.id().to_string(),
            name: view.name.clone(),
            mac_id: twin(&view.integration, mac).map(|here| here.definition.id.clone()),
        })
        .collect()
}

/// The same connector on this Mac, by address.
pub(super) fn twin<'a>(there: &Integration, mac: &'a [Integration]) -> Option<&'a Integration> {
    let url = there.url()?;
    mac.iter().find(|here| here.url() == Some(url))
}

/// One sign-in on the machine, its app from this Mac's twin. The login to
/// wait for and the page to open, or none when no sign-in was needed.
/// Blocking.
fn start_one(
    mac: &DesktopApi,
    machine: &DesktopApi,
    item: &ToSignIn,
    port_busy: &str,
) -> Result<Option<(String, String)>, String> {
    let client = item
        .mac_id
        .as_deref()
        .and_then(|id| mac.own_client(id).ok().flatten());
    let (client_id, client_secret) = match &client {
        Some((id, secret)) => (Some(id.as_str()), secret.as_deref()),
        None => (None, None),
    };
    match machine
        .start_connect(&item.id, client_id, client_secret)
        .map_err(|error| error.to_string())?
    {
        Start::NoAuthRequired => Ok(None),
        Start::Authorize {
            login_id,
            authorization_url,
        } => {
            super::machine_sign_in::open_way_back(machine, &authorization_url, |port| {
                port_busy.replace("{{port}}", &port.to_string())
            })
            .map_err(|error| error.to_string())?;
            Ok(Some((login_id, authorization_url)))
        }
        Start::Failed { message, .. } => Err(message),
    }
}

impl Settings {
    /// Signs in to these on the machine, one at a time: each opens in the
    /// browser and is waited for before the next.
    pub(super) fn sign_in_connectors_on_machine(&mut self, items: Vec<ToSignIn>, cx: &mut Context<Self>) {
        let place = &self.connectors.place;
        let (Some(mac), Some(machine_id), Some(machine_name)) = (
            self.general.api(),
            place.machine.clone(),
            self.connectors_machine_name(),
        ) else {
            return;
        };
        if items.is_empty() || place.run.is_some() {
            return;
        }
        let machine = mac.on_machine(&machine_id);
        let port_busy = cx.t("settings.connectors.machine.portBusy").to_string();
        self.connectors.place.run = Some(Run {
            queue: items.clone(),
            ..Run::default()
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let mut failed: Vec<String> = Vec::new();
            for item in items {
                let go_on = this
                    .update(cx, |settings, cx| {
                        let Some(run) = settings.connectors.place.run.as_mut() else {
                            return false;
                        };
                        if run.stopped {
                            return false;
                        }
                        run.now = Some(item.id.clone());
                        run.login = None;
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !go_on {
                    break;
                }
                let (here, there, one, busy) =
                    (mac.clone(), machine.clone(), item.clone(), port_busy.clone());
                let started = cx
                    .background_executor()
                    .spawn(async move { start_one(&here, &there, &one, &busy) })
                    .await;
                let finished = match started {
                    Ok(None) => Ok(()),
                    Err(error) => Err(error),
                    Ok(Some((login_id, page))) => {
                        let _ = this.update(cx, |settings, cx| {
                            if let Some(run) = settings.connectors.place.run.as_mut() {
                                run.login = Some(login_id.clone());
                            }
                            cx.open_url(&page);
                        });
                        let waiter = machine.clone();
                        match cx
                            .background_executor()
                            .spawn(async move { waiter.wait_connect(&login_id) })
                            .await
                        {
                            Ok(Finish::Connected { .. }) => Ok(()),
                            Ok(Finish::Failed { message, .. }) => Err(message),
                            Err(error) => Err(error.to_string()),
                        }
                    }
                };
                let _ = this.update(cx, |settings, cx| {
                    let Some(run) = settings.connectors.place.run.as_mut() else {
                        return;
                    };
                    let skipped = run.passed.contains(&item.id) || run.stopped;
                    run.now = None;
                    run.login = None;
                    match finished {
                        Ok(()) => run.done.push(item.id.clone()),
                        Err(error) => {
                            if !skipped {
                                failed.push(format!("{} ({error})", item.name));
                            }
                            run.passed.push(item.id.clone());
                        }
                    }
                    // Its row shows what the machine says now.
                    settings.load_connectors(cx);
                });
            }
            let _ = this.update(cx, |settings, cx| {
                let done = settings
                    .connectors
                    .place
                    .run
                    .take()
                    .map_or(0, |run| run.done.len());
                if failed.is_empty() {
                    if done > 0 {
                        Toaster::success(
                            cx.t_with(
                                "settings.connectors.machine.signedIn",
                                &Args::count(done as i64).with("machine", machine_name),
                            ),
                            cx,
                        );
                    }
                } else {
                    Toaster::error(
                        cx.t_with(
                            "settings.connectors.machine.signInFailed",
                            &Args::default()
                                .with("done", done.to_string())
                                .with("machine", machine_name)
                                .with("failed", failed.join(" · ")),
                        ),
                        cx,
                    );
                }
                settings.load_connectors(cx);
            });
        })
        .detach();
    }

    /// "Pular": the one in the browser is left for later.
    pub(super) fn skip_machine_sign_in(&mut self, cx: &mut Context<Self>) {
        let Some(run) = self.connectors.place.run.as_mut() else {
            return;
        };
        if let Some(now) = run.now.clone() {
            run.passed.push(now);
        }
        let login = run.login.clone();
        self.cancel_machine_login(login, cx);
    }

    /// "Parar": nothing more starts; what signed in stays.
    pub(super) fn stop_machine_sign_in(&mut self, cx: &mut Context<Self>) {
        let Some(run) = self.connectors.place.run.as_mut() else {
            return;
        };
        run.stopped = true;
        let login = run.login.clone();
        self.cancel_machine_login(login, cx);
    }

    fn cancel_machine_login(&mut self, login: Option<String>, cx: &mut Context<Self>) {
        cx.notify();
        let (Some(login), Some(api)) = (login, self.connectors_api()) else {
            return;
        };
        cx.background_executor()
            .spawn(async move {
                let _ = api.cancel_connect(&login);
            })
            .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn integration(id: &str, url: &str, check: Option<&str>) -> Integration {
        serde_json::from_value(serde_json::json!({
            "definition": {
                "id": id,
                "displayName": id,
                "transport": { "type": "http", "url": url },
                "enabled": true,
                "trust": { "currentFingerprint": "f", "decision": { "type": "trusted", "fingerprint": "f" } },
            },
            "connectionCheck": check.map(|state| serde_json::json!({ "state": state, "tools": [] })),
        }))
        .expect("integration")
    }

    #[test]
    fn the_ones_asking_to_sign_in_go_with_this_macs_twin() {
        let machine = vec![
            integration("m-slack", "https://mcp.slack.com/mcp", Some("needsAuth")),
            integration("m-sentry", "https://mcp.sentry.dev/mcp", Some("connected")),
            integration("m-new", "https://example.com/mcp", Some("needsAuth")),
        ];
        let mac = vec![integration("mac-slack", "https://mcp.slack.com/mcp", Some("connected"))];
        let waiting = to_sign_in(&machine, &mac);
        assert_eq!(waiting.len(), 2);
        assert_eq!(waiting[0].id, "m-slack");
        assert_eq!(waiting[0].mac_id.as_deref(), Some("mac-slack"));
        assert_eq!(waiting[1].mac_id, None);
    }

    #[test]
    fn a_run_says_who_is_done_now_waiting_or_left() {
        let item = |id: &str| ToSignIn {
            id: id.into(),
            name: id.into(),
            mac_id: None,
        };
        let run = Run {
            queue: vec![item("a"), item("b"), item("c"), item("d")],
            done: vec!["a".into()],
            passed: vec!["b".into()],
            now: Some("c".into()),
            ..Run::default()
        };
        assert_eq!(run.of("a"), Some(InRun::Done));
        assert_eq!(run.of("b"), None);
        assert_eq!(run.of("c"), Some(InRun::Now));
        assert_eq!(run.of("d"), Some(InRun::Queued));
        assert_eq!(run.of("elsewhere"), None);
        assert_eq!(run.now_name(), Some("c"));
    }
}
