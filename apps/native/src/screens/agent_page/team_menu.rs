//! Each agent's menu in the team's column, opened by a right click (Synara
//! 2.3: Stop moved from the column's foot to the app's menu and each
//! mate's): "Abrir conversa", "Editar…", "Parar" while it works (what it
//! stops, by the conversation's title) and "Excluir agente…" for an agent
//! that may go (`editor_delete::may_delete`).

use gpui::{AnyElement, Context, IntoElement, SharedString};

use super::AgentPage;
use super::editor_delete::may_delete;
use crate::data::agents::AgentState;
use crate::data::machine_care::reachable;
use crate::data::machine_lists::Reach;
use crate::i18n::{Args, Translate};
use crate::ui::{Menu, MenuEntry, MenuItem, Toaster};

impl AgentPage {
    /// The agent's conversations with a turn at work, with their titles.
    fn working(&self, agent_id: &str, cx: &gpui::App) -> Vec<(String, Option<String>)> {
        self.team(cx)
            .iter()
            .filter(|agent| agent.id == agent_id)
            .flat_map(|agent| agent.sessions.iter())
            .filter(|session| session.state == AgentState::Working)
            .map(|session| (session.session_id.clone(), session.title.clone()))
            .collect()
    }

    /// `row` with the agent's menu on a right click.
    pub(super) fn with_agent_menu(
        &self,
        index: usize,
        agent_id: &str,
        coordinator: bool,
        row: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page = cx.entity().downgrade();
        let id = agent_id.to_string();
        let preset = self
            .team(cx)
            .iter()
            .find(|agent| agent.id == agent_id)
            .and_then(|agent| agent.preset.clone());
        let working = self.working(agent_id, cx);
        // One that does not answer, or is older, changes nothing now.
        let here = reachable(self.place.as_deref(), cx)
            && self
                .machine(cx)
                .is_none_or(|team| team.reach != Reach::Away);
        let deletable = here && may_delete(agent_id, preset.as_deref());
        let open = cx.t("agents.menu.openConversation");
        let edit = cx.t("agents.menu.edit");
        let stop = match working.as_slice() {
            [] => None,
            [(_, Some(title))] => Some(cx.t_with(
                "agents.menu.stopTitled",
                &Args::default().with("title", title.clone()),
            )),
            _ => Some(cx.t_with("agents.menu.stopCount", &Args::count(working.len() as i64))),
        };
        let delete = cx.t("agents.menu.delete");
        Menu::context(
            SharedString::from(format!("team-agent-menu-{index}")),
            row,
            move |_, _| {
                let mut entries = Vec::new();
                {
                    let (page, id) = (page.clone(), id.clone());
                    entries.push(MenuEntry::Item(MenuItem::new(
                        open.clone(),
                        move |_, cx| {
                            let _ = page.update(cx, |page, cx| {
                                if coordinator {
                                    page.open_room(None, cx);
                                } else {
                                    page.show_conversation(id.clone(), cx);
                                }
                            });
                        },
                    )));
                }
                if here {
                    let (page, id) = (page.clone(), id.clone());
                    entries.push(MenuEntry::Item(MenuItem::new(
                        edit.clone(),
                        move |window, cx| {
                            let _ =
                                page.update(cx, |page, cx| page.open_sheet(id.clone(), window, cx));
                        },
                    )));
                }
                if let Some(stop) = &stop {
                    let (page, sessions) = (page.clone(), working.clone());
                    entries.push(MenuEntry::Item(MenuItem::new(
                        stop.clone(),
                        move |_, cx| {
                            let sessions: Vec<String> =
                                sessions.iter().map(|(id, _)| id.clone()).collect();
                            let _ = page.update(cx, |page, cx| page.stop_sessions(sessions, cx));
                        },
                    )));
                }
                if deletable {
                    entries.push(MenuEntry::Separator);
                    let (page, id) = (page.clone(), id.clone());
                    entries.push(MenuEntry::Item(
                        MenuItem::new(delete.clone(), move |window, cx| {
                            let _ = page.update(cx, |page, cx| {
                                page.open_sheet(id.clone(), window, cx);
                                if let Some((editor, _)) = &page.editor {
                                    editor.update(cx, |editor, cx| {
                                        editor.confirm_delete = true;
                                        cx.notify();
                                    });
                                }
                            });
                        })
                        .destructive(),
                    ));
                }
                entries
            },
        )
        .min_width(200.0)
        .into_any_element()
    }

    /// "Parar": the agent's running turns stop; what ended stays.
    fn stop_sessions(&mut self, sessions: Vec<String>, cx: &mut Context<Self>) {
        let Some(api) = self.place_api() else {
            Toaster::error(cx.t("native.desktopClosed"), cx);
            return;
        };
        cx.spawn(async move |_, cx| {
            let failed = cx
                .background_executor()
                .spawn(async move {
                    sessions
                        .iter()
                        .filter(|session| api.abort(session).is_err())
                        .count()
                })
                .await;
            if failed > 0 {
                cx.update(|cx| {
                    Toaster::error(
                        cx.t_with("agents.team.stopAllFailed", &Args::count(failed as i64)),
                        cx,
                    )
                });
            }
        })
        .detach();
    }
}
