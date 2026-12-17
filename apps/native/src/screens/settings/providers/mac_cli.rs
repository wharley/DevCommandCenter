//! This Mac's agent CLIs as Provedores' detail shows them: each one's
//! version and folder, and whether a newer release is out. The same
//! `/api/v1/cli-updates` a machine answers, asked of this Mac's DCC once
//! per opening of the page.

use gpui::{Context, Task};

use super::super::Settings;
use crate::data::machine_agents::CliCheck;

#[derive(Default)]
pub(in crate::screens::settings) struct MacCli {
    /// None until this Mac's DCC answered.
    pub checked: Option<CliCheck>,
    _check: Option<Task<()>>,
}

impl Settings {
    pub(in crate::screens::settings) fn load_mac_cli(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.general.api() else {
            return;
        };
        if self.providers.mac_cli._check.is_some() {
            return;
        }
        self.providers.mac_cli._check = Some(cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { api.machine_cli_updates() })
                .await;
            let _ = this.update(cx, |settings, cx| {
                settings.providers.mac_cli.checked = Some(read.unwrap_or_default());
                cx.notify();
            });
        }));
    }
}
