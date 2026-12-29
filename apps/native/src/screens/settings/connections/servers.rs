//! "Adicionar servidor" on the Máquinas page: the form (address, port,
//! user, name, password or "usar minha chave SSH", with `~/.ssh/config`'s
//! names suggested), then the steps card: checking the machine's key
//! ("É esta a máquina?"), then the install-and-pair job read every second
//! until it ends ready, installed but not paired, failed or stopped.

use crate::i18n::{heard, say, say_with};
use std::time::Instant;

use gpui::{AppContext, Context, Entity, Subscription, Window};

use super::super::Settings;
use super::message;
use crate::data::desktop_api::ApiError;
use crate::data::servers::{HostTrust, ServerAddress, ServerCheck, ServerJob, SshHost};
use crate::ui::Toaster;
use crate::ui::text_input::{TextInput, TextInputEvent};

/// Where adding a server is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Adding {
    Form,
    /// Reading the machine's key.
    Checking,
    /// "É esta a máquina?" / "A chave mudou".
    Confirm(ServerCheck),
    /// Keeping the key, then starting.
    Starting,
    Job(ServerJob),
}

pub(in crate::screens::settings) struct Servers {
    /// `None`: the list of machines shows.
    pub(super) adding: Option<Adding>,
    pub(in crate::screens::settings) address: Entity<TextInput>,
    pub(super) port: Entity<TextInput>,
    pub(super) user: Entity<TextInput>,
    pub(in crate::screens::settings) name: Entity<TextInput>,
    pub(in crate::screens::settings) password: Entity<TextInput>,
    /// "usar minha chave SSH" instead of a password.
    pub(super) use_key: bool,
    pub(super) hosts: Vec<SshHost>,
    hosts_read: bool,
    /// Why the last try stopped before any step ran.
    pub(super) error: Option<String>,
    read_at: Option<Instant>,
    _inputs: Vec<Subscription>,
}

impl Servers {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Settings>) -> Self {
        let field = |placeholder: &str, window: &mut Window, cx: &mut Context<Settings>| {
            let placeholder = placeholder.to_string();
            cx.new(|cx| TextInput::new(window, cx).with_placeholder(placeholder))
        };
        let address = field(&say("machines.server.addressExample"), window, cx);
        let port = field("22", window, cx);
        let user = field("root", window, cx);
        let name = field("VPS Hostinger", window, cx);
        let password = cx.new(|cx| {
            TextInput::new(window, cx)
                .with_placeholder(say("machines.server.passwordField"))
                .masked()
        });
        let inputs = [&address, &port, &user, &name, &password]
            .into_iter()
            .map(|input| {
                cx.subscribe(input, |settings, _, event, cx| match event {
                    TextInputEvent::Changed => cx.notify(),
                    TextInputEvent::Submitted => settings.connect_server(cx),
                    TextInputEvent::Cancelled => settings.close_server(cx),
                    _ => {}
                })
            })
            .collect();
        Self {
            adding: None,
            address,
            port,
            user,
            name,
            password,
            use_key: false,
            hosts: Vec::new(),
            hosts_read: false,
            error: None,
            read_at: None,
            _inputs: inputs,
        }
    }

    #[cfg(test)]
    pub(in crate::screens::settings) fn force_read(&mut self) {
        self.read_at = None;
    }

    /// A job already running, as if "Conectar" had started it.
    #[cfg(test)]
    pub(in crate::screens::settings) fn show_job_for_test(&mut self, _: &mut Context<Settings>) {
        self.adding = Some(Adding::Job(ServerJob {
            id: "j1".into(),
            name: "VPS Hostinger".into(),
            outcome: crate::data::servers::JobOutcome {
                state: "running".into(),
                ..Default::default()
            },
            ..Default::default()
        }));
    }

    pub(in crate::screens::settings) fn job(&self) -> Option<&ServerJob> {
        match &self.adding {
            Some(Adding::Job(job)) => Some(job),
            _ => None,
        }
    }

    /// `~/.ssh/config`'s names that fit what is typed (all while empty),
    /// none once one is picked.
    pub(super) fn suggestions(&self, typed: &str) -> Vec<SshHost> {
        let typed = typed.trim().to_lowercase();
        if self
            .hosts
            .iter()
            .any(|host| host.alias.to_lowercase() == typed)
        {
            return Vec::new();
        }
        self.hosts
            .iter()
            .filter(|host| {
                typed.is_empty()
                    || host.alias.to_lowercase().contains(&typed)
                    || host.host.contains(&typed)
            })
            .take(4)
            .cloned()
            .collect()
    }
}

/// The error the server gave, in its words (they are in Portuguese).
fn said(error: ApiError, fallback: &str) -> String {
    match error {
        ApiError::Refused { message, .. } if !message.trim().is_empty() => message,
        other => message(other, fallback),
    }
}

impl Settings {
    fn server_address(&self, cx: &Context<Self>) -> ServerAddress {
        let servers = &self.connections.servers;
        ServerAddress {
            address: servers.address.read(cx).text().trim().to_string(),
            port: servers.port.read(cx).text().trim().parse().ok(),
            user: servers.user.read(cx).text().trim().to_string(),
        }
    }

    /// The name on the card: the one typed, else the address.
    pub(super) fn server_name(&self, cx: &Context<Self>) -> String {
        let servers = &self.connections.servers;
        let name = servers.name.read(cx).text().trim().to_string();
        if name.is_empty() {
            servers.address.read(cx).text().trim().to_string()
        } else {
            name
        }
    }

    /// "+" beside Provedores' places: the form to add a machine, clean.
    pub fn start_adding_machine(&mut self, cx: &mut Context<Self>) {
        self.open_add_server(true, cx);
    }

    /// "+ Adicionar servidor" (and "Adicionar outro": a clean form).
    pub(super) fn open_add_server(&mut self, clean: bool, cx: &mut Context<Self>) {
        let servers = &mut self.connections.servers;
        servers.adding = Some(Adding::Form);
        servers.error = None;
        if clean {
            for input in [
                servers.address.clone(),
                servers.port.clone(),
                servers.user.clone(),
                servers.name.clone(),
                servers.password.clone(),
            ] {
                input.update(cx, |input, cx| input.set_text(String::new(), cx));
            }
        }
        if !servers.hosts_read {
            servers.hosts_read = true;
            if let Some(api) = self.general.api() {
                cx.spawn(async move |this, cx| {
                    let read = cx
                        .background_executor()
                        .spawn(async move { api.ssh_hosts() })
                        .await;
                    let _ = this.update(cx, |settings, cx| {
                        settings.connections.servers.hosts = read.unwrap_or_default();
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        cx.notify();
    }

    /// A `~/.ssh/config` name picked under the address.
    pub(super) fn pick_ssh_host(&mut self, host: SshHost, cx: &mut Context<Self>) {
        let servers = &self.connections.servers;
        servers
            .address
            .update(cx, |input, cx| input.set_text(host.alias.clone(), cx));
        servers
            .user
            .update(cx, |input, cx| input.set_text(host.user.clone(), cx));
        if host.port != 22 {
            servers
                .port
                .update(cx, |input, cx| input.set_text(host.port.to_string(), cx));
        }
        // An alias carries its own key: no password to ask for.
        self.connections.servers.use_key = true;
        cx.notify();
    }

    /// Back to the list, or the list again once a job ended ("Fechar").
    pub(super) fn close_server(&mut self, cx: &mut Context<Self>) {
        let servers = &mut self.connections.servers;
        if servers.job().is_some_and(ServerJob::running) {
            return;
        }
        let ended = servers.job().is_some();
        servers.adding = None;
        servers.error = None;
        servers
            .password
            .update(cx, |input, cx| input.set_text(String::new(), cx));
        if ended {
            self.load_machines(cx);
        }
        cx.notify();
    }

    /// "Conectar": the machine's key first, then the job.
    pub(in crate::screens::settings) fn connect_server(&mut self, cx: &mut Context<Self>) {
        if self.connections.servers.adding != Some(Adding::Form) {
            return;
        }
        let address = self.server_address(cx);
        if address.address.is_empty() {
            return;
        }
        let servers = &self.connections.servers;
        if !servers.use_key && servers.password.read(cx).text().is_empty() {
            self.connections.servers.error = Some(say("machines.server.needPassword"));
            cx.notify();
            return;
        }
        let Some(api) = self.general.api() else {
            return;
        };
        self.connections.servers.adding = Some(Adding::Checking);
        self.connections.servers.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let asked = address.clone();
            let check = cx
                .background_executor()
                .spawn(async move { api.check_server(&asked) })
                .await;
            let _ = this.update(cx, |settings, cx| {
                if settings.connections.servers.adding != Some(Adding::Checking) {
                    return;
                }
                match check {
                    Ok(check) if check.trust == HostTrust::Known => settings.start_server(None, cx),
                    Ok(check) => settings.connections.servers.adding = Some(Adding::Confirm(check)),
                    Err(error) => {
                        settings.back_to_form(said(error, &say("machines.server.checkFailed")), cx)
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn back_to_form(&mut self, error: String, cx: &mut Context<Self>) {
        self.connections.servers.adding = Some(Adding::Form);
        self.connections.servers.error = Some(error);
        cx.notify();
    }

    /// "Confiar": keeps the key the person saw, then starts.
    pub(super) fn trust_server(&mut self, cx: &mut Context<Self>) {
        let Some(Adding::Confirm(check)) = self.connections.servers.adding.clone() else {
            return;
        };
        let fingerprint = match check.trust {
            HostTrust::Unknown { fingerprint, .. } | HostTrust::Changed { fingerprint, .. } => {
                fingerprint
            }
            HostTrust::Known => return,
        };
        self.start_server(Some(fingerprint), cx);
    }

    fn start_server(&mut self, trusting: Option<String>, cx: &mut Context<Self>) {
        let Some(api) = self.general.api() else {
            return;
        };
        let address = self.server_address(cx);
        let name = self.server_name(cx);
        let servers = &self.connections.servers;
        let password = (!servers.use_key).then(|| servers.password.read(cx).text().to_string());
        self.connections.servers.adding = Some(Adding::Starting);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let started = cx
                .background_executor()
                .spawn(async move {
                    if let Some(fingerprint) = trusting {
                        api.trust_server(&address, &fingerprint)?;
                    }
                    api.add_server(&address, &name, password.as_deref())
                })
                .await;
            let _ = this.update(cx, |settings, cx| {
                let servers = &mut settings.connections.servers;
                if servers.adding != Some(Adding::Starting) {
                    return;
                }
                match started {
                    Ok(job) => {
                        servers.adding = Some(Adding::Job(job));
                        servers.read_at = Some(Instant::now());
                        // Used once: it is not kept, here either.
                        servers
                            .password
                            .update(cx, |input, cx| input.set_text(String::new(), cx));
                    }
                    Err(error) => {
                        settings.back_to_form(said(error, &say("machines.server.startFailed")), cx)
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Asked every second while a job runs (the section's poll).
    pub(in crate::screens::settings) fn follow_server_job(&mut self, cx: &mut Context<Self>) {
        let servers = &mut self.connections.servers;
        let Some(id) = servers
            .job()
            .filter(|job| job.running())
            .map(|job| job.id.clone())
        else {
            return;
        };
        if servers
            .read_at
            .is_some_and(|at| at.elapsed().as_millis() < 900)
        {
            return;
        }
        servers.read_at = Some(Instant::now());
        let Some(api) = self.general.api() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { api.server_job(&id) })
                .await;
            let _ = this.update(cx, |settings, cx| {
                let Ok(job) = read else {
                    return;
                };
                let servers = &mut settings.connections.servers;
                if servers.job().is_some_and(|shown| shown.id == job.id) {
                    let ready = job.outcome.state == "ready";
                    servers.adding = Some(Adding::Job(job));
                    if ready {
                        settings.load_machines(cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// "Parar".
    pub(super) fn stop_server_job(&mut self, cx: &mut Context<Self>) {
        let (Some(job), Some(api)) = (self.connections.servers.job().cloned(), self.general.api())
        else {
            return;
        };
        cx.background_executor()
            .spawn(async move { api.stop_server_job(&job.id) })
            .detach();
        self.connections.servers.read_at = None;
    }

    /// "Conectar de novo": pairs again, nothing reinstalled.
    pub(super) fn pair_server_again(&mut self, cx: &mut Context<Self>) {
        let (Some(job), Some(api)) = (self.connections.servers.job().cloned(), self.general.api())
        else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let again = cx
                .background_executor()
                .spawn(async move { api.pair_server_again(&job.id) })
                .await;
            let _ = this.update(cx, |settings, cx| {
                match again {
                    Ok(job) => settings.connections.servers.adding = Some(Adding::Job(job)),
                    Err(error) => {
                        Toaster::error(heard(&said(error, &say("machines.server.pairFailed"))), cx)
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// "Tentar de novo": the form as it was (the password typed again).
    pub(super) fn retry_server(&mut self, cx: &mut Context<Self>) {
        self.open_add_server(false, cx);
    }

    /// "Copiar detalhes": what went wrong, for a message or an issue.
    pub(super) fn copy_server_details(&mut self, cx: &mut Context<Self>) {
        let Some(job) = self.connections.servers.job() else {
            return;
        };
        let mut text = format!("{} ({})\n", job.name, job.address);
        for step in &job.steps {
            text.push_str(&format!(
                "{} {}: {}\n",
                step.state,
                step.step,
                step.detail.as_deref().map(heard).unwrap_or_default()
            ));
        }
        if let Some(reason) = &job.outcome.reason {
            text.push_str(&format!(
                "{}\n",
                say_with("machines.server.reason", &[("reason", &heard(reason))])
            ));
        }
        for problem in &job.outcome.problems {
            text.push_str(&format!(
                "{} → {}\n",
                heard(&problem.what),
                heard(&problem.fix)
            ));
        }
        if let Some(details) = job.outcome.details.as_ref().filter(|d| !d.is_empty()) {
            text.push_str(&format!("\n{details}\n"));
        }
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        Toaster::success(say("machines.server.copied"), cx);
    }
}
