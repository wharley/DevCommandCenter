//! The menu bar's "Agentes" (Synara 2.3 moved Stop all off the Mates
//! column): open Agentes, start a new agent, pause or resume the team, and
//! stop everything it runs (asked first, on the page). The shell answers the
//! actions (`screens::shell::agents_menu_actions`); the pause's label follows the
//! team's state, so the menus are set again when it changes.

use gpui::{App, Menu, MenuItem, actions};

use crate::i18n::Translate;

actions!(
    dcc_agents,
    [
        /// "Abrir Agentes".
        OpenAgents,
        /// "Novo agente…".
        NewAgent,
        /// "Pausar agentes" / "Retomar agentes".
        ToggleAgentsPause,
        /// "Parar todos os agentes…", confirmed on the page.
        StopAllAgents
    ]
);

/// The "Agentes" menu, its pause line as the team is now.
pub fn menu(cx: &App) -> Menu {
    let paused = crate::screens::agent_page::team_foot::paused(cx);
    Menu::new(cx.t("agents.menu.title").to_string()).items([
        MenuItem::action(cx.t("agents.menu.open").to_string(), OpenAgents),
        MenuItem::action(cx.t("agents.menu.newAgent").to_string(), NewAgent),
        MenuItem::separator(),
        MenuItem::action(
            cx.t(if paused {
                "agents.room.resume"
            } else {
                "agents.room.pause"
            })
            .to_string(),
            ToggleAgentsPause,
        ),
        MenuItem::action(cx.t("agents.menu.stopAll").to_string(), StopAllAgents),
    ])
}
