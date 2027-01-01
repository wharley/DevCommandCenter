//! What a task's menus offer about the task itself: pin it, float its
//! conversation over the other apps, complete it. The row's ⋯ menu shows the
//! first two among its own; a right click on the row shows all three over
//! the project's (`project_menu`).

use gpui::{Context, WeakEntity, Window};

use super::Sidebar;
use super::actions::PendingAction;
use crate::data::task_place::TaskPlace;
use crate::data::tasks::{TaskStatus, TaskSummary};
use crate::i18n::Translate;
use crate::screens::float_chat::Seed;
use crate::ui::{Icon, MenuEntry, MenuItem};

pub fn pin(sidebar: &WeakEntity<Sidebar>, task: &TaskSummary, cx: &gpui::App) -> MenuEntry {
    let (sidebar, id) = (sidebar.clone(), task.id.clone());
    let pinned = task.pinned_at.is_some();
    let (icon, label) = if pinned {
        ("pin-off", "sidebar.unpinWorkspace")
    } else {
        ("pin", "sidebar.pinWorkspace")
    };
    MenuItem::new(cx.t(label), move |window, cx| {
        let _ = sidebar.update(cx, |sidebar, cx| {
            sidebar.set_pinned(&id, !pinned, window, cx)
        });
    })
    .icon(Icon::new(icon).stroke(1.9))
    .into()
}

pub fn float(sidebar: &WeakEntity<Sidebar>, task: &TaskSummary, cx: &gpui::App) -> MenuEntry {
    let (sidebar, id) = (sidebar.clone(), task.id.clone());
    MenuItem::new(cx.t("sidebar.floatTask"), move |window, cx| {
        let _ = sidebar.update(cx, |sidebar, cx| sidebar.float_task(&id, window, cx));
    })
    .icon(Icon::new("app-window").stroke(1.9))
    .into()
}

/// The right click's; none for a task out of the list.
pub fn entries(
    sidebar: &WeakEntity<Sidebar>,
    task: &TaskSummary,
    busy: bool,
    cx: &gpui::App,
) -> Vec<MenuEntry> {
    if !task.status.is_selectable() {
        return Vec::new();
    }
    let mut entries = vec![pin(sidebar, task, cx), float(sidebar, task, cx)];
    if task.status == TaskStatus::Ready {
        let (sidebar, id) = (sidebar.clone(), task.id.clone());
        entries.push(
            MenuItem::new(cx.t("sidebar.completeTask"), move |window, cx| {
                let _ = sidebar.update(cx, |sidebar, cx| {
                    sidebar.run_row_action(&id, PendingAction::Complete, window, cx)
                });
            })
            .icon(Icon::new("circle-check").stroke(1.9))
            .disabled(busy)
            .into(),
        );
    }
    entries
}

impl Sidebar {
    /// What the floating window needs to open on a listed task.
    pub(super) fn seed_of(&self, task_id: &str, cx: &gpui::App) -> Option<Seed> {
        let task = self.state.task(task_id)?;
        let names: Vec<&str> = task
            .members
            .iter()
            .map(|member| member.project_name.as_str())
            .collect();
        let project = if names.len() > 1 {
            names.join(", ")
        } else if task.is_conversation() {
            cx.t("noProject.label").to_string()
        } else {
            self.project_for(task)
                .map(|project| project.display_name.clone())
                .unwrap_or_default()
        };
        Some(Seed {
            task: task.id.clone(),
            machine: TaskPlace::machine_of(&task.root_path),
            title: task.display_title().to_string(),
            project,
            provider: self.state.data.provider_ids.get(task_id).cloned(),
            ..Seed::default()
        })
    }

    /// "Abrir em janela flutuante": the main window stays as it is.
    pub(super) fn float_task(&mut self, task_id: &str, _: &mut Window, cx: &mut Context<Self>) {
        let Some(seed) = self.seed_of(task_id, cx) else {
            return;
        };
        self.wake_quietly(task_id, cx);
        self.state.saw(task_id);
        cx.notify();
        // Its window reads the app, this one included: once this event ends.
        cx.defer(move |cx| crate::app::float_chat::open(seed, None, cx));
    }

    /// A fresh list: a floating task's result was seen there, and one that
    /// was completed or put on hold floats no more.
    pub(super) fn sync_floating(&mut self, cx: &mut Context<Self>) {
        for id in crate::data::foreground::floating_tasks(cx) {
            let Some(task) = self.state.task(&id) else {
                continue;
            };
            if task.status.is_selectable() {
                self.state.saw(&id);
            } else {
                crate::app::float_chat::close(&id, cx);
            }
        }
    }
}
