//! The agent's watches on its page (`dcc_core::domain::agent_watch`), in
//! "Gatilhos, rotinas e vigias": what it is watching, where it stands, and
//! "Remover". The agent asks for them in its conversation (`dcc_watch`).

use gpui::{AnyElement, Context, SharedString, prelude::*};

use super::AgentPage;
use super::agent_info::{info_icon, info_row};
use crate::data::watches::{Watches, now_line, read, title};
use crate::i18n::{Args, Translate};
use crate::ui::{Button, ButtonSize, ButtonVariant, Toaster};

impl AgentPage {
    pub(super) fn watch_rows(&self, agent_id: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let watches: Vec<_> = cx
            .try_global::<Watches>()
            .map(|watches| watches.of(agent_id).cloned().collect())
            .unwrap_or_default();
        watches
            .into_iter()
            .enumerate()
            .map(|(index, watch)| {
                let (key, args) = title(&watch);
                let args = args
                    .into_iter()
                    .fold(Args::default(), |all, (name, value)| all.with(name, value));
                let sub = if watch.state.last_error.is_some() {
                    cx.t("agents.watches.failing").to_string()
                } else {
                    match now_line(&watch) {
                        Some(line) => format!("{} · {line}", cx.t("agents.watches.sub")),
                        None if matches!(
                            watch.target,
                            dcc_core::domain::agent_watch::WatchTarget::CheckBack { .. }
                        ) =>
                        {
                            cx.t("agents.watches.sub").to_string()
                        }
                        None => cx.t("agents.watches.waiting").to_string(),
                    }
                };
                let (agent, id) = (watch.agent_id.clone(), watch.id.clone());
                info_row(
                    SharedString::from(format!("agent-info-watch-{index}")),
                    info_icon("eye", cx),
                    cx.t_with(key, &args),
                    Some((SharedString::from(sub), None)),
                    None,
                    false,
                    cx,
                )
                .child(
                    Button::new(SharedString::from(format!("agent-watch-remove-{index}")))
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(move |page, _, _, cx| {
                            page.remove_watch(agent.clone(), id.clone(), cx);
                        }))
                        .child(cx.t("agents.watches.remove")),
                )
                .into_any_element()
            })
            .collect()
    }

    fn remove_watch(&self, agent: String, id: String, cx: &mut Context<Self>) {
        let Some(api) = self.api.clone() else {
            Toaster::error(cx.t("native.desktopClosed"), cx);
            return;
        };
        if cx.has_global::<Watches>() {
            let gone = id.clone();
            cx.update_global::<Watches, _>(|watches, _| {
                watches.list.retain(|watch| watch.id != gone)
            });
        }
        cx.notify();
        cx.spawn(async move |_, cx| {
            let done = cx
                .background_executor()
                .spawn(async move { api.delete_watch(&agent, &id).map(|()| read()) })
                .await;
            let _ = cx.update(|cx| match done {
                Ok(list) => cx.set_global(Watches { list }),
                Err(error) => Toaster::error(error.to_string(), cx),
            });
        })
        .detach();
    }
}
