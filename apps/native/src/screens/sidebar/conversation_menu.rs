//! The menu of a conversation without a project, the same on its row and on
//! its header's ⋯ (`docs/mockups/conversa-sem-projeto.html`, screen 3,
//! local).

use gpui::{App, Context, WeakEntity, Window};

use super::Sidebar;
use super::actions::PendingAction;
use crate::data::task_place::TaskPlace;
use crate::data::tasks::{TaskStatus, TaskSummary};
use crate::i18n::Translate;
use crate::ui::{Icon, MenuEntry, MenuItem};

/// How far a conversation is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Started {
    /// Nothing was said yet.
    #[default]
    No,
    Idle,
    Working,
}

fn item(
    sidebar: &WeakEntity<Sidebar>,
    task: &TaskSummary,
    icon: &'static str,
    label: &'static str,
    act: impl Fn(&mut Sidebar, &str, &mut Window, &mut Context<Sidebar>) + 'static,
    cx: &App,
) -> MenuItem {
    let (sidebar, id) = (sidebar.clone(), task.id.clone());
    MenuItem::new(cx.t(label), move |window, cx| {
        let _ = sidebar.update(cx, |sidebar, cx| act(sidebar, &id, window, cx));
    })
    .icon(Icon::new(icon).stroke(1.9))
}

pub(crate) fn entries(
    sidebar: &WeakEntity<Sidebar>,
    task: &TaskSummary,
    busy: bool,
    started: Started,
    cx: &App,
) -> Vec<MenuEntry> {
    let mut entries: Vec<MenuEntry> = Vec::new();
    let listed = task.status.is_selectable();
    if listed {
        let pinned = task.pinned_at.is_some();
        let (icon, label) = if pinned {
            ("pin-off", "noProject.unpin")
        } else {
            ("pin", "noProject.pin")
        };
        entries.push(
            item(
                sidebar,
                task,
                icon,
                label,
                move |sidebar, id, window, cx| sidebar.set_pinned(id, !pinned, window, cx),
                cx,
            )
            .into(),
        );
    }
    entries.push(
        item(
            sidebar,
            task,
            "pencil",
            "noProject.rename",
            |sidebar, id, window, cx| sidebar.rename_in_sight(id, window, cx),
            cx,
        )
        .into(),
    );
    // Before its first message there is nothing to follow in a window.
    if listed && started != Started::No {
        entries.push(
            item(
                sidebar,
                task,
                "app-window",
                "noProject.float",
                |sidebar, id, window, cx| sidebar.float_task(id, window, cx),
                cx,
            )
            .into(),
        );
    }
    // A machine's folder is not on this computer to be shown.
    if TaskPlace::machine_of(&task.root_path).is_none() {
        let root = std::path::PathBuf::from(task.root_path.trim());
        let label = if cfg!(target_os = "macos") {
            "noProject.reveal"
        } else {
            "noProject.revealOther"
        };
        entries.push(
            MenuItem::new(cx.t(label), move |_, cx| cx.reveal_path(&root))
                .icon(Icon::new("folder-open").stroke(1.9))
                .into(),
        );
    }
    entries.push(MenuEntry::Separator);
    // Before its first message there is nothing to make a project of.
    if listed && started != Started::No {
        let working = started == Started::Working;
        let entry = item(
            sidebar,
            task,
            "folder-git-2",
            "noProject.makeProject",
            |sidebar, id, window, cx| sidebar.open_make_project(id, window, cx),
            cx,
        )
        .disabled(busy || working);
        entries.push(
            if working {
                entry.detail(cx.t("noProject.makeProjectWait"))
            } else {
                entry
            }
            .into(),
        );
        entries.push(MenuEntry::Separator);
    }
    if task.status == TaskStatus::Ready {
        entries.push(
            item(
                sidebar,
                task,
                "circle-check",
                "noProject.complete",
                |sidebar, id, window, cx| {
                    sidebar.run_row_action(id, PendingAction::Complete, window, cx)
                },
                cx,
            )
            .disabled(busy)
            .into(),
        );
    }
    entries.push(
        item(
            sidebar,
            task,
            "trash-2",
            "noProject.delete",
            |sidebar, id, _, cx| sidebar.open_delete_conversation(id, cx),
            cx,
        )
        .destructive()
        .disabled(busy)
        .into(),
    );
    entries
}

impl Sidebar {
    /// The header's ⋯: the open conversation's entries.
    pub(crate) fn conversation_entries(
        &self,
        task_id: &str,
        cx: &mut Context<Self>,
    ) -> Vec<MenuEntry> {
        let Some(task) = self.state.task(task_id) else {
            return Vec::new();
        };
        let busy = self.pending.contains_key(task_id);
        let started = self.conversation_started(task_id);
        entries(&cx.entity().downgrade(), task, busy, started, cx)
    }

    pub(super) fn conversation_started(&self, task_id: &str) -> Started {
        match self.state.data.activities.get(task_id) {
            None => Started::No,
            Some(activity) if activity.is_turn_open() => Started::Working,
            Some(_) => Started::Idle,
        }
    }

    /// Renames on the row, opening a list that is put away.
    fn rename_in_sight(&mut self, task_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(super::SidebarEvent::ShowList);
        self.start_rename(task_id, window, cx);
    }
}
