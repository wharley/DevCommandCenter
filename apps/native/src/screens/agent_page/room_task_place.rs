//! Where a task card's task is, when that is a machine: under its title the
//! project, the branch and the machine, and at its foot that it opens here.

use gpui::{AnyElement, App, SharedString, div, prelude::*, px};

use super::room::TeamRoom;
use super::team_computers::machine_args;
use crate::data::machine_places;
use crate::data::task_place::TaskPlace;
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::Icon;

impl TeamRoom {
    /// The line under the title and the foot's words; none for a task of
    /// this computer.
    pub(super) fn task_machine(
        &self,
        task_id: &str,
        project: &str,
        cx: &App,
    ) -> Option<(AnyElement, SharedString)> {
        let machine = TaskPlace::machine_of_task(task_id)?;
        let name = machine_places::of_machine(&machine).name;
        let branch = self
            .sidebar
            .read(cx)
            .tasks()
            .iter()
            .find(|task| task.id == task_id)
            .map(|task| task.branch.clone())
            .unwrap_or_default();
        let colors = &cx.theme().colors;
        let dot = || div().flex_none().child("·");
        let line = div()
            .debug_selector(|| "room-task-machine".into())
            .flex()
            .items_center()
            .gap(px(4.0))
            .min_w_0()
            .text_size(px(11.5))
            .text_color(colors.muted_foreground)
            .when(!project.is_empty(), |line| {
                line.child(div().flex_none().child(project.to_string()))
                    .child(dot())
            })
            .when(!branch.is_empty(), |line| {
                line.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(crate::theme::fonts::MONO)
                        .child(branch),
                )
                .child(dot())
            })
            .child(div().flex_none().child(Icon::new("server").size(12.0)))
            .child(div().min_w_0().truncate().child(name.clone()))
            .into_any_element();
        let foot = cx.t_with(
            if cfg!(target_os = "macos") {
                "agents.computers.taskOpens"
            } else {
                "agents.computers.taskOpensOther"
            },
            &machine_args(&name),
        );
        Some((line, foot))
    }
}
