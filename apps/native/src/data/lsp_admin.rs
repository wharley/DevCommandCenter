//! The hub as Settings and the strip's buttons see it: "Ativar" (install
//! into `~/.dcc/lsp`), "Parar", and the list of what runs where.

use std::sync::Arc;

use dcc_infra::lsp::Language;
use gpui::Context;

use super::{LspHub, ServerState, TaskPlace};

/// Installs a language's server; the version on success.
pub type Installer = Arc<dyn Fn(Language) -> Result<String, String> + Send + Sync>;

#[cfg(not(test))]
pub(super) fn real_installer() -> Installer {
    Arc::new(dcc_infra::lsp::install)
}

/// Tests never run npm unless they set an installer.
#[cfg(test)]
pub(super) fn real_installer() -> Installer {
    Arc::new(|_| Err("no installer in tests".into()))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Install {
    Running,
    Failed(String),
}

/// One server, for Settings.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerInfo {
    pub root: String,
    pub language: Language,
    pub name: String,
    pub state: ServerState,
    pub pid: Option<u32>,
}

impl LspHub {
    pub fn set_installer(&mut self, installer: Installer) {
        self.installer = installer;
    }

    pub fn install_state(&self, language: Language) -> Option<&Install> {
        self.installs.get(&(None, language))
    }

    /// The install for the computer a checkout lives on.
    pub fn install_state_at(&self, root: &str, language: Language) -> Option<&Install> {
        self.installs.get(&(TaskPlace::machine_of(root), language))
    }

    /// "Ativar"/"Atualizar" on this Mac (Settings).
    pub fn install(&mut self, language: Language, cx: &mut Context<Self>) {
        let installer = self.installer.clone();
        self.run_install(None, language, move || installer(language), cx);
    }

    /// "Ativar" for a checkout: on this Mac, or on the task's machine,
    /// where its server runs (F1b).
    pub fn install_at(&mut self, root: &str, language: Language, cx: &mut Context<Self>) {
        let Some(place) = TaskPlace::of(root, None).filter(|place| !place.is_local()) else {
            self.install(language, cx);
            return;
        };
        let machine = place.machine.clone();
        self.run_install(
            machine,
            language,
            move || super::remote::install(&place, language),
            cx,
        );
    }

    /// npm in the background; once it is there, the checkouts of that
    /// computer that wanted it start their server.
    fn run_install(
        &mut self,
        machine: Option<String>,
        language: Language,
        run: impl FnOnce() -> Result<String, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let key = (machine, language);
        if self.installs.get(&key) == Some(&Install::Running) {
            return;
        }
        self.installs.insert(key.clone(), Install::Running);
        cx.spawn(async move |hub, cx| {
            let result = cx.background_executor().spawn(async move { run() }).await;
            let _ = hub.update(cx, |hub, cx| hub.installed(key, result, cx));
        })
        .detach();
        cx.notify();
    }

    fn installed(
        &mut self,
        key: (Option<String>, Language),
        result: Result<String, String>,
        cx: &mut Context<Self>,
    ) {
        let language = key.1;
        match result {
            Ok(_) => {
                self.installs.remove(&key);
                self.dismissed.remove(&language);
                let waiting: Vec<_> = self
                    .servers
                    .iter()
                    .filter(|(server_key, server)| {
                        server_key.1 == language
                            && TaskPlace::machine_of(&server_key.0) == key.0
                            && matches!(server.state, ServerState::Missing | ServerState::Crashed)
                    })
                    .map(|(server_key, _)| server_key.clone())
                    .collect();
                for waiting_key in waiting {
                    if let Some(server) = self.servers.get_mut(&waiting_key) {
                        server.crashes = 0;
                    }
                    self.start(&waiting_key, cx);
                }
            }
            Err(error) => {
                self.installs.insert(key, Install::Failed(error));
            }
        }
        cx.notify();
    }

    /// "Parar": every server of the language stops; a checkout with files
    /// of it open keeps them and says so.
    pub fn stop_language(&mut self, language: Language, cx: &mut Context<Self>) {
        let keys: Vec<_> = self
            .servers
            .keys()
            .filter(|key| key.1 == language)
            .cloned()
            .collect();
        for key in keys {
            let idle = self.servers.get(&key).is_some_and(|s| s.docs.is_empty());
            if idle {
                self.stop(&key, cx);
                continue;
            }
            let Some(server) = self.servers.get_mut(&key) else {
                continue;
            };
            server.generation += 1;
            server._start = None;
            server._idle = None;
            server.diagnostics.clear();
            server.progress.clear();
            server.state = ServerState::Stopped;
            if let Some(connection) = server.connection.take() {
                cx.background_executor()
                    .spawn(async move { connection.shutdown() })
                    .detach();
            }
        }
        cx.notify();
    }

    /// What runs, or wants to, in each checkout.
    pub fn servers(&self) -> Vec<ServerInfo> {
        let mut list: Vec<ServerInfo> = self
            .servers
            .iter()
            .map(|(key, server)| ServerInfo {
                root: key.0.clone(),
                language: key.1,
                name: server.name.clone(),
                state: server.state.clone(),
                pid: server.connection.as_ref().and_then(|c| c.pid()),
            })
            .collect();
        list.sort_by(|a, b| (a.language, &a.root).cmp(&(b.language, &b.root)));
        list
    }
}
