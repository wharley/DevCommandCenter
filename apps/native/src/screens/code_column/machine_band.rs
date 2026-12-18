//! "na VPS Hostinger · ~/projetos/…" under the column's tabs when its task
//! runs on another machine (`docs/mockups/tarefa-na-maquina.html`, local):
//! the files, changes and history it shows are read there.

use gpui::{AnyElement, App, SharedString, div, prelude::*, px};

use crate::i18n::Translate;
use crate::theme::ActiveTheme;

/// The machine's folder as a person reads it: its home as `~`.
fn shown_folder(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').collect();
    match parts.as_slice() {
        ["", "home", _user, rest @ ..] => format!("~/{}", rest.join("/")),
        ["", "root", rest @ ..] => format!("~/{}", rest.join("/")),
        _ => path.to_string(),
    }
}

pub(super) fn machine_band(machine_root: Option<&str>, cx: &App) -> Option<AnyElement> {
    let root = machine_root?;
    let (_, place) = crate::data::machine_places::of_path(root)?;
    let folder = crate::data::task_place::TaskPlace::of(root, None)
        .map(|place| shown_folder(&place.root))
        .unwrap_or_default();
    let colors = cx.theme().colors.clone();
    let tag = crate::ui::machine_place::machine_tag(&place, place.name.clone(), 11.0, cx);
    Some(
        div()
            .debug_selector(|| "code-column-machine".into())
            .flex()
            .flex_shrink_0()
            .min_w_0()
            .items_center()
            .gap(px(5.0))
            .mx(px(8.0))
            .mt(px(6.0))
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(7.0))
            .bg(colors.muted.opacity(0.6))
            .text_size(px(11.0))
            .text_color(colors.muted_foreground)
            .child(cx.t("machinePlace.onMachineIn"))
            .child(tag)
            .when(!folder.is_empty(), |band| {
                band.child("·")
                    .child(div().min_w_0().truncate().child(SharedString::from(folder)))
            })
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::shown_folder;

    #[test]
    fn the_machine_home_reads_as_a_tilde() {
        assert_eq!(shown_folder("/home/dcc/projetos/app"), "~/projetos/app");
        assert_eq!(shown_folder("/srv/app"), "/srv/app");
    }
}
