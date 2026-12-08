//! The hub as Settings and the strip's buttons see it: "Ativar" (install
//! into `~/.dcc/lsp`), "Parar", and the list of what runs where.

use std::sync::Arc;

use dcc_infra::lsp::Language;
use gpui::Context;

use super::{LspHub, ServerState};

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
        self.installs.get(&language)
    }

    /// "Ativar"/"Atualizar": npm in the background; once it is there, the
    /// checkouts that wanted it start their server.
    pub fn install(&mut self, language: Language, cx: &mut Context<Self>) {
        if self.installs.get(&language) == Some(&Install::Running) {
            return;
        }
        self.installs.insert(language, Install::Running);
        let installer = self.installer.clone();
        cx.spawn(async move |hub, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { installer(language) })
                .await;
            let _ = hub.update(cx, |hub, cx| hub.installed(language, result, cx));
        })
        .detach();
        cx.notify();
    }

    fn installed(
        &mut self,
        language: Language,
        result: Result<String, String>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(_) => {
                self.installs.remove(&language);
                self.dismissed.remove(&language);
                let waiting: Vec<_> = self
                    .servers
                    .iter()
                    .filter(|(key, server)| {
                        key.1 == language
                            && matches!(server.state, ServerState::Missing | ServerState::Crashed)
                    })
                    .map(|(key, _)| key.clone())
                    .collect();
                for key in waiting {
                    if let Some(server) = self.servers.get_mut(&key) {
                        server.crashes = 0;
                    }
                    self.start(&key, cx);
                }
            }
            Err(error) => {
                self.installs.insert(language, Install::Failed(error));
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
