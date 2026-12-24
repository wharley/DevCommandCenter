//! The list itself: "2 projetos" with "Entregar os 2" while two or more
//! wait for the person, and one row per project. With more than three, the
//! ones without changes fold into one line.

use gpui::{AnyElement, App, Context, FontWeight, Hsla, SharedString, div, prelude::*, px};

use super::super::CodeColumn;
use crate::data::delivery_rail::Standing;
use crate::data::project_delivery::{Need, ProjectDelivery};
use crate::i18n::{Args, I18n, Translate};
use crate::project::ProjectGlyph;
use crate::screens::sidebar::labels::{amber_text, emerald_text};
use crate::theme::tailwind as tw;
use crate::theme::{ActiveTheme, fonts};
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, tabular_nums};

/// More rows than this and the unchanged ones fold.
const SHOWN_WHOLE: usize = 3;

/// "3 arquivos para commitar", "PR #41 · checks rodando", "Sem mudanças".
pub(crate) fn standing_text(delivery: &ProjectDelivery, cx: &App) -> SharedString {
    let Some(standing) = delivery.standing else {
        return cx.t("commit.rail.status.reading");
    };
    let label = delivery.request_label;
    match (standing, &delivery.request) {
        (Standing::Idle, _) => cx.t("codeColumn.projects.unchanged"),
        (Standing::ToCommit | Standing::ToPush, _) => cx.t_with(
            &format!("commit.rail.status.{}", standing.key()),
            &Args::count(i64::from(delivery.count)),
        ),
        (Standing::ToRequest, _) | (_, None) => cx.t_with(
            &format!("commit.rail.status.{}", standing.key()),
            &Args::default().with("label", label),
        ),
        (_, Some((number, _))) => {
            let state = cx.t(&format!("codeColumn.projects.state.{}", standing.key()));
            format!("{label} #{number} · {state}").into()
        }
    }
}

pub(crate) fn standing_color(delivery: &ProjectDelivery, cx: &App) -> Hsla {
    match delivery.need() {
        Need::Stopped => cx.theme().colors.destructive,
        Need::Step => amber_text(cx),
        Need::Ready | Need::Delivered => emerald_text(cx),
        Need::Waiting | Need::Nothing => cx.theme().colors.muted_foreground,
    }
}

/// "+51 −3".
pub(crate) fn line_counts(additions: u32, deletions: u32, cx: &App) -> AnyElement {
    div()
        .flex()
        .flex_shrink_0()
        .gap(px(5.0))
        .font_family(fonts::MONO)
        .font_features(tabular_nums())
        .text_size(px(11.0))
        .child(
            div()
                .text_color(tw::EMERALD_500.hsla())
                .child(format!("+{additions}")),
        )
        .child(
            div()
                .text_color(cx.theme().colors.destructive)
                .child(format!("−{deletions}")),
        )
        .into_any_element()
}

fn row(
    column: &CodeColumn,
    index: usize,
    delivery: &ProjectDelivery,
    cx: &mut Context<CodeColumn>,
) -> AnyElement {
    let project = &column.project_list()[index];
    let shown = column
        .shown_project()
        .is_some_and(|shown| shown.id == project.id);
    let colors = cx.theme().colors.clone();
    let hover = colors.accent.opacity(0.5);
    let id = project.id.clone();
    div()
        .id(SharedString::from(format!("code-project-{id}")))
        .debug_selector({
            let name = project.name.clone();
            move || format!("code-project-{name}")
        })
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(8.0))
        .px(px(8.0))
        .py(px(6.0))
        .rounded(px(8.0))
        .cursor_pointer()
        .when(shown, |row| row.bg(colors.accent))
        .when(!shown, |row| row.hover(move |style| style.bg(hover)))
        .on_click(cx.listener(move |column, _, _, cx| column.show_project(&id, cx)))
        .child(
            ProjectGlyph::new(
                project.icon.as_deref(),
                project.color.as_deref(),
                Some(&project.seed),
            )
            .tile(18.0),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.5))
                        .line_height(px(17.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.foreground)
                        .child(SharedString::from(project.name.clone())),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(11.0))
                        .line_height(px(16.0))
                        .text_color(standing_color(delivery, cx))
                        .child(standing_text(delivery, cx)),
                ),
        )
        .when(delivery.additions > 0 || delivery.deletions > 0, |row| {
            row.child(line_counts(delivery.additions, delivery.deletions, cx))
        })
        .into_any_element()
}

/// "Sem mudanças: loja-app, loja-infra e loja-temas ▸"
fn unchanged_line(names: Vec<String>, open: bool, cx: &mut Context<CodeColumn>) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let foreground = colors.foreground;
    let names = crate::i18n::joined(&names, cx.global::<I18n>().locale());
    let text = cx.t_with(
        "codeColumn.projects.unchangedList",
        &Args::default().with("names", names),
    );
    div()
        .id("code-projects-unchanged")
        .debug_selector(|| "code-projects-unchanged".into())
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(4.0))
        .pl(px(34.0))
        .pr(px(8.0))
        .pt(px(6.0))
        .pb(px(2.0))
        .text_size(px(11.0))
        .text_color(colors.muted_foreground)
        .cursor_pointer()
        .hover(move |style| style.text_color(foreground))
        .on_click(cx.listener(|column, _, _, cx| {
            column.projects.unchanged_open = !column.projects.unchanged_open;
            cx.notify();
        }))
        .child(div().min_w_0().truncate().child(text))
        .child(
            Icon::new(if open {
                "chevron-down"
            } else {
                "chevron-right"
            })
            .size(11.0),
        )
        .into_any_element()
}

pub(in crate::screens::code_column) fn project_list(
    column: &CodeColumn,
    cx: &mut Context<CodeColumn>,
) -> Option<AnyElement> {
    let task = column.projects.task.as_ref()?;
    // A delegation's worktree is on review: no project of the list.
    if column.delegation_review.is_some() {
        return None;
    }
    let colors = cx.theme().colors.clone();
    let deliveries = column.project_deliveries();
    let isolated = task.isolated();
    let title = cx.t_with(
        "codeColumn.projects.count",
        &Args::count(task.list.len() as i64),
    );
    let waiting = column.deliverable_count();
    let shown = column.shown_project().map(|project| project.id.clone());
    let folds = |index: usize| {
        task.list.len() > SHOWN_WHOLE
            && deliveries[index].unchanged()
            && shown.as_deref() != Some(task.list[index].id.as_str())
    };
    let folded: Vec<usize> = (0..task.list.len()).filter(|index| folds(*index)).collect();
    let open = column.projects.unchanged_open;
    // One alone reads as well in its own row.
    let folded = if folded.len() > 1 { folded } else { Vec::new() };
    let rows: Vec<AnyElement> = (0..task.list.len())
        .filter(|index| !folded.contains(index))
        .map(|index| row(column, index, &deliveries[index], cx))
        .collect();
    let line = (!folded.is_empty()).then(|| {
        let names = folded
            .iter()
            .map(|index| task.list[*index].name.clone())
            .collect();
        unchanged_line(names, open, cx)
    });
    let unfolded: Vec<AnyElement> = folded
        .iter()
        .filter(|_| open)
        .map(|index| row(column, *index, &deliveries[*index], cx))
        .collect();
    let deliver = (isolated && waiting > 1).then(|| {
        Button::new("code-projects-deliver")
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .height(24.0)
            .padding_x(9.0)
            .text_size(11.5)
            .disabled(column.delivery.busy)
            .on_click(cx.listener(|column, _, window, cx| column.open_batch(window, cx)))
            .child(Icon::new("arrow-up").size(12.0))
            .child(cx.t_with("codeColumn.projects.deliver", &Args::count(waiting as i64)))
    });
    Some(
        div()
            .debug_selector(|| "code-projects".into())
            .flex()
            .flex_col()
            .flex_shrink_0()
            .border_b_1()
            .border_color(colors.border.opacity(0.6))
            .px(px(8.0))
            .pt(px(4.0))
            .pb(px(8.0))
            .child(
                div()
                    .flex()
                    .h(px(28.0))
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .px(px(4.0))
                    .text_size(px(11.0))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.foreground)
                            .child(title),
                    )
                    .children(deliver),
            )
            .child(
                div()
                    .id("code-projects-rows")
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    // A task with many projects leaves room for its files.
                    .max_h(px(286.0))
                    .overflow_y_scroll()
                    .children(rows)
                    .children(line)
                    .children(unfolded),
            )
            .when(!isolated, |list| {
                list.child(
                    div()
                        .mt(px(8.0))
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(8.0))
                        .bg(colors.muted.opacity(0.6))
                        .text_size(px(11.0))
                        .text_color(colors.muted_foreground)
                        .child(cx.t("codeColumn.projects.local")),
                )
            })
            .into_any_element(),
    )
}
