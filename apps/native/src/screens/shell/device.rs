//! The Device panel (an iOS Simulator) beside the conversation, opened from
//! the header's phone or by an agent's `dcc_device_open`. It stays while the
//! person moves between tasks and shows each task's own simulator.

use std::sync::Arc;

use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    AnyElement, AppContext, Context, Entity, Subscription, Window, canvas, div, prelude::*, px,
};

use super::Shell;
use crate::screens::device::agent::{AgentHost, AgentRequest, name_choice};
use crate::screens::device::floating::{self, Presentation};
use crate::screens::device::owners::Owner;
use crate::screens::device::{DeviceEvent, DevicePanel};

/// The tasks among `tasks` that were completed, archived or deleted.
fn finished_tasks(tasks: Vec<String>) -> Vec<String> {
    use dcc_core::domain::workspace::{WorkspaceId, WorkspaceState};
    use dcc_core::ports::WorkspaceRepo;
    if tasks.is_empty() {
        return tasks;
    }
    let db = crate::data::loader::database_path();
    let Ok(repo) = dcc_infra::db::SqliteWorkspaceRepo::open(&db) else {
        return Vec::new();
    };
    tasks
        .into_iter()
        .filter(|id| {
            match futures::executor::block_on(repo.get_workspace(&WorkspaceId(id.clone()))) {
                Ok(Some(task)) => {
                    matches!(
                        task.state,
                        WorkspaceState::Completed | WorkspaceState::Archived
                    )
                }
                // Gone from here: deleted, unless it is a machine's task
                // (listed from the machine, with no row here).
                Ok(None) => crate::data::task_place::TaskPlace::machine_of_task(id).is_none(),
                Err(_) => false,
            }
        })
        .collect()
}

pub(super) type OpenDevice = (Entity<DevicePanel>, Subscription);

/// The agents' simulator tools reach the panel from here on.
pub(super) fn serve_agents(window: &mut Window, cx: &mut Context<Shell>) {
    if cfg!(test) {
        return;
    }
    let (requests, mut received) = mpsc::unbounded();
    dcc_server::device_tools::register_device_host(Arc::new(AgentHost::new(requests)));
    cx.spawn_in(window, async move |shell, cx| {
        while let Some(request) = received.next().await {
            let handled = shell.update_in(cx, |shell, window, cx| {
                shell.agent_device(request, window, cx)
            });
            if handled.is_err() {
                return;
            }
        }
    })
    .detach();
}

impl Shell {
    fn agent_device(&mut self, request: AgentRequest, window: &mut Window, cx: &mut Context<Self>) {
        match request {
            AgentRequest::Open { udid, owner, reply } => {
                // The person watches from the conversation's corner; the
                // panel stays as they left it when it is beside it.
                if self.device.is_none() {
                    self.create_device(Presentation::Floating, window, cx);
                }
                if let Some((panel, _)) = &self.device {
                    panel.update(cx, |panel, cx| {
                        if panel.presentation == Presentation::Hidden {
                            panel.set_presentation(Presentation::Floating, cx);
                        }
                        panel.agent_open(owner, udid, reply, cx)
                    });
                }
            }
            AgentRequest::Choose { udid, owner, reply } => {
                let panel = self.device.as_ref().map(|(panel, _)| panel.read(cx));
                name_choice(panel, owner, udid, reply, cx);
            }
            AgentRequest::Did { udid, action } => {
                if let Some((panel, _)) = &self.device {
                    panel.update(cx, |panel, cx| panel.agent_did(&udid, action, cx));
                }
            }
            AgentRequest::Link { udid, reply } => {
                let link = match &self.device {
                    Some((panel, _)) => panel.read(cx).agent_link(&udid),
                    None => Err("the Device panel was closed; call dcc_device_open".into()),
                };
                let _ = reply.send(link);
            }
        }
    }

    /// The header's phone: opens the panel, brings the picture in the
    /// corner back beside the conversation, or closes the panel.
    pub(super) fn toggle_device(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.device {
            None => self.create_device(Presentation::Docked, window, cx),
            Some((panel, _)) if panel.read(cx).presentation != Presentation::Docked => {
                panel.update(cx, |panel, cx| {
                    panel.set_presentation(Presentation::Docked, cx)
                });
            }
            Some(_) => self.device = None,
        }
        self.sync_header(cx);
        cx.notify();
    }

    fn create_device(
        &mut self,
        presentation: Presentation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let corner = self.prefs.device_preview_corner;
        let panel = cx.new(|cx| {
            let mut panel = DevicePanel::new(cx);
            panel.presentation = presentation;
            panel.corner = corner;
            panel
        });
        let events = cx.subscribe_in(&panel, window, |shell, _, event, window, cx| match event {
            DeviceEvent::Closed => {
                shell.device = None;
                shell.sync_header(cx);
                cx.notify();
            }
            DeviceEvent::Presentation => {
                shell.sync_header(cx);
                cx.notify();
            }
            DeviceEvent::AskAgent(text) => shell.device_to_agent(text, window, cx),
            DeviceEvent::Moved(corner) => {
                shell.prefs.device_preview_corner = *corner;
                if let Err(error) = shell.prefs.save(&shell.prefs_path) {
                    eprintln!("[dcc-native] could not save the picture's corner: {error}");
                }
                cx.notify();
            }
        });
        self.device = Some((panel, events));
        self.device_task_changed(cx);
    }

    /// "Pedir ao agente": into the composer's draft, for the person to send.
    fn device_to_agent(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let composer = self.conversation.read(cx).composer.clone();
        if composer.update(cx, |composer, cx| composer.append_text(text, window, cx)) {
            self.conversation
                .update(cx, |conversation, cx| conversation.focus_composer_soon(cx));
        }
    }

    /// The task on screen, as the Device panel names it.
    fn task_on_screen(&self, cx: &gpui::App) -> Option<Owner> {
        let data = self.conversation.read(cx).data()?;
        let title = data
            .workspace_name
            .clone()
            .filter(|name| !name.trim().is_empty())
            .or_else(|| data.branch.clone())
            .unwrap_or_else(|| data.task_id.clone());
        Some(Owner {
            task_id: data.task_id.clone(),
            title,
        })
    }

    /// The panel follows the task on screen to its own simulator; the
    /// simulators of tasks that finished go down.
    pub(super) fn device_task_changed(&mut self, cx: &mut Context<Self>) {
        let Some((panel, _)) = &self.device else {
            return;
        };
        let panel = panel.clone();
        let task = self.task_on_screen(cx);
        let (same, held) = {
            let panel = panel.read(cx);
            (panel.task == task, panel.owners.tasks())
        };
        if same {
            return;
        }
        let finished = finished_tasks(held);
        panel.update(cx, |panel, cx| panel.task_changed(task, &finished, cx));
    }

    /// The panel beside the conversation (not the picture in its corner).
    pub(super) fn device_open(&self, cx: &gpui::App) -> bool {
        self.device
            .as_ref()
            .is_some_and(|(panel, _)| panel.read(cx).presentation == Presentation::Docked)
    }

    /// The conversation with the panel at its right, or with the picture
    /// in its corner.
    pub(super) fn with_device(&self, content: AnyElement, cx: &gpui::App) -> AnyElement {
        let Some((panel, _)) = &self.device else {
            return content;
        };
        let shown = panel.read(cx);
        if shown.presentation != Presentation::Docked {
            let corner = shown.corner;
            let area = shown.area.clone();
            let place = div().absolute();
            let place = if corner.is_top() {
                place.top(px(floating::TOP))
            } else {
                place.bottom(px(floating::bottom(f32::from(area.get().size.width))))
            };
            let place = if corner.is_left() {
                place.left(px(floating::EDGE))
            } else {
                place.right(px(floating::EDGE))
            };
            return div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(content)
                .child(
                    canvas(move |bounds, _, _| area.set(bounds), |_, _, _, _| {})
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                )
                .child(place.child(panel.clone()))
                .into_any_element();
        }
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(content),
            )
            .child(panel.clone())
            .into_any_element()
    }
}
