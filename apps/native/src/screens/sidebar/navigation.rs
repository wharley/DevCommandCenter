//! The panel's top: "Nova tarefa" in its rounded box, the floating
//! terminal and the code column beside it. The places moved to the rail
//! (`app_rail`).

use gpui::{
    BoxShadow, ClickEvent, Context, Hsla, SharedString, Window, div, point, prelude::*, px,
};

use super::{Sidebar, SidebarEvent};
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::{Icon, tabular_nums};

/// The page a navigation row stands for, when it is the one on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavPage {
    NewTask,
    PullRequests,
    /// The team's screen (an agent's page).
    Agents,
    Notes,
    Skills,
    /// A page beside the rail: Máquinas (`Connections`), Provedores
    /// (`Model`) or Conectores (`Integrations`).
    Place(crate::screens::settings::SectionId),
}

impl NavPage {
    /// An area of its own: beside the rail goes the area's list, not the
    /// tasks (the rail mockup, as Synara does). "Nova tarefa" belongs to
    /// the tasks.
    pub fn is_area(self) -> bool {
        !matches!(self, NavPage::NewTask)
    }
}

pub use crate::ui::surface_edge;

/// The 1px edge drawn inside a box, so it takes no room.
fn inset_edge(color: Hsla) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(0.0),
        spread_radius: px(1.0),
        inset: true,
    }
}

/// `aria-current="page"`: `--dcc-shadow-card` plus a 1px inset edge.
pub(super) fn current_shadow(edge: Hsla) -> Vec<BoxShadow> {
    crate::ui::card_shadow()
        .into_iter()
        .chain([inset_edge(edge)])
        .collect()
}

struct Entry {
    id: &'static str,
    icon: &'static str,
    stroke: f32,
    icon_color: Option<Hsla>,
    label: SharedString,
    /// New task reads in full foreground; the others are muted until hovered.
    primary: bool,
    current: bool,
    count: usize,
    /// The count needs the person (amber).
    urgent: bool,
    event: SidebarEvent,
}

impl Sidebar {
    /// The reviewed pull requests with news, beside "Pull Requests".
    pub fn set_pr_news(&mut self, count: usize, cx: &mut Context<Self>) {
        if self.pr_news != count {
            self.pr_news = count;
            cx.notify();
        }
    }
}

pub fn render(sidebar: &Sidebar, cx: &mut Context<Sidebar>) -> impl IntoElement {
    let theme = cx.theme();
    let current = sidebar.current_page;
    let has_selection = sidebar.state.selected_task_id.is_some();
    let new_task = row(
        Entry {
            id: "nav-new-task",
            icon: "plus",
            stroke: 1.9,
            icon_color: Some(theme.colors.accent_calm),
            label: cx.t("sidebar.newWorkspace"),
            primary: true,
            current: current == Some(NavPage::NewTask),
            count: 0,
            urgent: false,
            event: SidebarEvent::NewTask,
        },
        cx,
    );
    // The left edge lines up with "Tarefas" and the rows, the right one with
    // the buttons of `tasks_header`.
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(4.0))
        .my(px(12.0))
        .ml(px(12.0))
        .mr(px(8.0))
        .child(div().flex_1().min_w_0().child(new_task))
        .child(super::header::floating_terminal_toggle(
            "floating-terminal-toggle",
            crate::ui::tooltip::Side::Bottom,
            cx,
        ))
        .children(has_selection.then(|| {
            super::header::code_column_toggle(
                "code-column-toggle",
                crate::ui::tooltip::Side::Bottom,
                cx,
            )
        }))
}

fn row(entry: Entry, cx: &mut Context<Sidebar>) -> gpui::AnyElement {
    let theme = cx.theme();
    let colors = &theme.colors;
    let hover = colors.accent.opacity(0.5);
    let text = if entry.primary || entry.current {
        colors.foreground
    } else {
        colors.muted_foreground
    };
    let hover_text = colors.foreground;
    let (count_bg, count_fg) = if entry.urgent {
        let amber = if theme.appearance == crate::theme::Appearance::Dark {
            crate::theme::tailwind::AMBER_400.hsla()
        } else {
            crate::theme::tailwind::AMBER_600.hsla()
        };
        (
            crate::theme::tailwind::AMBER_500.hsla().opacity(0.14),
            amber,
        )
    } else {
        (colors.foreground.opacity(0.05), text)
    };
    let count_id = format!("{}-count", entry.id);
    let event = entry.event;
    let icon = Icon::new(entry.icon).stroke(entry.stroke);
    let icon = match entry.icon_color {
        Some(color) => icon.color(color),
        None => icon,
    };
    div()
        .id(entry.id)
        .flex()
        .items_center()
        .gap(px(10.0))
        .h(px(34.0))
        .w_full()
        .px(px(10.0))
        .rounded(theme.radius.control)
        .cursor_pointer()
        .text_color(text)
        .when(entry.current, |row| {
            row.bg(colors.popover)
                .shadow(current_shadow(surface_edge(theme)))
        })
        .when(!entry.current, |row| {
            row.bg(colors.background.opacity(0.45))
                .shadow(vec![inset_edge(surface_edge(theme))])
                .hover(move |style| style.bg(hover).text_color(hover_text))
        })
        .on_click(cx.listener(move |_, _: &ClickEvent, _: &mut Window, cx| cx.emit(event.clone())))
        .child(icon)
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(gpui::FontWeight::MEDIUM)
                .child(entry.label),
        )
        .when(entry.count > 0, |row| {
            row.child(
                div()
                    .debug_selector(move || count_id)
                    .ml_auto()
                    .px(px(6.0))
                    .rounded_full()
                    .bg(count_bg)
                    .text_color(count_fg)
                    .text_size(px(10.0))
                    .font_features(tabular_nums())
                    .child(entry.count.to_string()),
            )
        })
        .into_any_element()
}
