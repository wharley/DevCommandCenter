//! The project menu's "Só neste Mac" rows while a machine is chosen
//! (mockup E1, screen 6): a project the machine lacks reads
//! "só neste Mac · clonar na {máquina}" and, picked, is cloned there before
//! its task starts (`clone_account` says with which account).

use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::NewTaskView;
use crate::project::ProjectGlyph;
use crate::theme::ActiveTheme;
use crate::ui::spinner;

pub(super) fn rows(view: &NewTaskView, cx: &mut Context<NewTaskView>) -> Vec<AnyElement> {
    if view.clonable.is_empty() || view.remote.is_none() {
        return Vec::new();
    }
    let colors = cx.theme().colors.clone();
    let machine = view
        .place
        .as_ref()
        .and_then(|id| view.machines.iter().find(|machine| &machine.id == id))
        .map(|machine| machine.name.clone())
        .unwrap_or_default();
    let busy = view.busy();
    let hover = colors.accent;
    let mut rows = vec![
        div()
            .mt(px(4.0))
            .px(px(8.0))
            .py(px(6.0))
            .text_size(px(12.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(colors.muted_foreground)
            .child("Só neste Mac")
            .into_any_element(),
    ];
    for (index, clonable) in view.clonable.iter().enumerate() {
        let project = &clonable.project;
        let pending = view.pending.as_deref() == Some(project.id.as_str());
        let chosen = clonable.clone();
        rows.push(
            div()
                .id(("new-task-clone", index))
                .debug_selector(move || format!("new-task-clone-{index}"))
                .flex()
                .items_center()
                .gap(px(10.0))
                .rounded(px(4.0))
                .px(px(8.0))
                .py(px(8.0))
                .opacity(if busy && !pending { 0.5 } else { 0.85 })
                .when(!busy, |row| {
                    row.cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .on_click(
                            cx.listener(move |view, _, _, cx| view.pick_to_clone(&chosen, cx)),
                        )
                })
                .child(
                    ProjectGlyph::new(
                        project.icon.as_deref(),
                        project.color.as_deref(),
                        Some(project.root_path.as_str()),
                    )
                    .tile(24.0),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.0))
                                .line_height(px(16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .child(SharedString::from(project.display_name.clone())),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(4.0))
                                .text_size(px(10.0))
                                .line_height(px(14.0))
                                .text_color(colors.muted_foreground)
                                .child("só neste Mac ·")
                                .child(
                                    div()
                                        .text_color(colors.foreground)
                                        .underline()
                                        .truncate()
                                        .child(format!("clonar na {machine}")),
                                ),
                        ),
                )
                .when(pending, |row| {
                    row.child(spinner(("new-task-clone-busy", index), 14.0))
                })
                .into_any_element(),
        );
    }
    rows
}
