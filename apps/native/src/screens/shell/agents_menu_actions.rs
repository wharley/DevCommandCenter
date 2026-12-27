//! What the menu bar's "Agentes" does (`app::agents_menu`): Agentes opens
//! (on "Novo agente" or the stop-all question when asked), and the pause
//! goes on or off.

use gpui::{Context, Window};

use super::Shell;
use crate::data::desktop_api::DesktopApi;
use crate::i18n::Translate;
use crate::screens::agent_page::team_foot::{TeamOnScreen, paused_on, set_paused_on};
use crate::ui::Toaster;

impl Shell {
    pub(super) fn menu_new_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_agents(window, cx);
        if let Some((page, _)) = &self.agent_page {
            page.update(cx, |page, cx| page.open_new_agent(window, cx));
        }
    }

    pub(super) fn menu_toggle_pause(&mut self, cx: &mut Context<Self>) {
        let there = TeamOnScreen::get(cx).map(|(machine, _)| machine);
        let on = !paused_on(there.as_deref(), cx);
        set_paused_on(there.as_deref(), on, DesktopApi::load(), cx);
        cx.notify();
    }

    /// Asked first on the page, as the column's foot did; with nothing
    /// running there is nothing to ask.
    pub(super) fn menu_stop_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_agents(window, cx);
        let Some((page, _)) = &self.agent_page else {
            return;
        };
        let running = page.read(cx).running_sessions(cx).len();
        if running == 0 {
            Toaster::info(cx.t("agents.menu.nothingRunning"), cx);
            return;
        }
        page.update(cx, |page, cx| {
            page.confirm_stop_all = true;
            cx.notify();
        });
    }
}
