//! The sheet of "Entregar os 2": the review of the messages, then each
//! project's result as it comes.

use gpui::{AnyElement, Context, Focusable, FontWeight, SharedString, Window, div, prelude::*, px};

use super::super::CodeColumn;
use super::super::delivery::field;
use super::batch::{Batch, Item, Outcome, Prepared, Stage};
use super::view::line_counts;
use crate::i18n::{Args, Translate};
use crate::project::ProjectGlyph;
use crate::theme::ActiveTheme;
use crate::theme::tailwind as tw;
use crate::ui::{
    Button, ButtonSize, ButtonVariant, Checkbox, Dialog, Icon, Tooltip, dialog_footer,
    dialog_header, spinner,
};

fn id(name: &str, index: usize) -> SharedString {
    format!("batch-{name}-{index}").into()
}

fn small(name: &str, index: usize, label: SharedString) -> Button {
    Button::new(id(name, index))
        .variant(ButtonVariant::Outline)
        .size(ButtonSize::Sm)
        .height(24.0)
        .padding_x(9.0)
        .text_size(11.5)
        .child(label)
}

/// Icon and name, cut before what is on the right.
fn identity(item: &Item) -> [AnyElement; 2] {
    let project = &item.project;
    [
        ProjectGlyph::new(
            project.icon.as_deref(),
            project.color.as_deref(),
            Some(&project.seed),
        )
        .tile(18.0)
        .into_any_element(),
        div()
            .min_w_0()
            .truncate()
            .text_size(px(13.0))
            .font_weight(FontWeight::SEMIBOLD)
            .child(SharedString::from(project.name.clone()))
            .into_any_element(),
    ]
}

fn note(text: impl Into<SharedString>, cx: &Context<CodeColumn>) -> AnyElement {
    div()
        .mt(px(4.0))
        .text_size(px(12.0))
        .line_height(px(17.0))
        .text_color(cx.theme().colors.muted_foreground)
        .child(text.into())
        .into_any_element()
}

fn card(cx: &Context<CodeColumn>) -> gpui::Div {
    div()
        .min_w_0()
        .rounded(px(10.0))
        .border_1()
        .border_color(cx.theme().colors.border)
        .px(px(12.0))
        .py(px(10.0))
}

fn line() -> gpui::Div {
    div().flex().min_w_0().items_center().gap(px(8.0))
}

fn review_card(
    batch: &Batch,
    index: usize,
    window: &Window,
    cx: &mut Context<CodeColumn>,
) -> AnyElement {
    let item = &batch.items[index];
    let entity = cx.entity().downgrade();
    let (additions, deletions) = (
        item.project.delivery.additions,
        item.project.delivery.deletions,
    );
    let steps = cx.t(&format!(
        "codeColumn.projects.batch.steps.{}",
        item.steps.key()
    ));
    let message = item.message.as_ref().map(|message| {
        if item.prepared == Prepared::Loading {
            return line()
                .mt(px(8.0))
                .h(px(36.0))
                .text_size(px(12.0))
                .text_color(cx.theme().colors.muted_foreground)
                .child(spinner(id("preparing", index), 12.0))
                .child(cx.t("commit.preview.preparing"))
                .into_any_element();
        }
        let writing = matches!(&batch.drafting, Some((at, _)) if *at == index);
        let tip = if writing {
            cx.t("commit.draft.stop")
        } else {
            cx.t("commit.draft.write")
        };
        let draft = Button::new(id("draft", index))
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::IconXs)
            .muted()
            .disabled(batch.drafting.is_some() && !writing)
            .child(if writing {
                spinner(id("draft-spin", index), 14.0).into_any_element()
            } else {
                Icon::new("sparkles").size(14.0).into_any_element()
            })
            .on_click(cx.listener(move |column, _, _, cx| column.draft_in_batch(index, cx)));
        let focus = message.read(cx).focus_handle(cx);
        let content = line()
            .w_full()
            .child(div().flex_1().min_w_0().child(message.clone()))
            .child(Tooltip::text(id("draft-tip", index), draft, tip))
            .into_any_element();
        div()
            .mt(px(8.0))
            .child(field(content, &focus, None, false, window, cx))
            .into_any_element()
    });
    let failed = match &item.prepared {
        Prepared::Failed(reason) => Some(note(reason.clone(), cx)),
        _ => None,
    };
    card(cx)
        .child(
            line()
                .child(Checkbox::new(id("pick", index), item.picked).on_toggle(
                    move |picked, _, cx| {
                        let _ =
                            entity.update(cx, |column, cx| column.pick_in_batch(index, picked, cx));
                    },
                ))
                .children(identity(item))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.0))
                        .text_color(cx.theme().colors.muted_foreground)
                        .child(steps),
                )
                .when(additions > 0 || deletions > 0, |line| {
                    line.child(line_counts(additions, deletions, cx))
                }),
        )
        .children(message.filter(|_| failed.is_none()))
        .children(failed)
        .into_any_element()
}

/// What the result says under the project's name.
fn outcome_text(item: &Item, cx: &Context<CodeColumn>) -> SharedString {
    let label = item.project.delivery.request_label;
    let args = Args::default().with("label", label);
    match &item.outcome {
        Outcome::Waiting => cx.t("codeColumn.projects.batch.waiting"),
        Outcome::Running => cx.t("codeColumn.projects.batch.running"),
        Outcome::Delivered(_) => cx.t_with(
            &format!("codeColumn.projects.batch.done.{}", item.steps.key()),
            &args,
        ),
        Outcome::Stopped(reason) => {
            let args = args.with("reason", reason.clone());
            let committed = item.steps.commit && !item.left.commit;
            let sent = item.steps.push && !item.left.push;
            if sent && item.left.request {
                cx.t_with("codeColumn.projects.batch.stoppedAtRequest", &args)
            } else if committed && item.left.push {
                cx.t_with("codeColumn.projects.batch.stoppedAtPush", &args)
            } else {
                reason.clone().into()
            }
        }
    }
}

fn result_card(batch: &Batch, index: usize, cx: &mut Context<CodeColumn>) -> AnyElement {
    let item = &batch.items[index];
    let colors = cx.theme().colors.clone();
    let mark = match &item.outcome {
        Outcome::Running => spinner(id("running", index), 10.0).into_any_element(),
        outcome => div()
            .size(px(7.0))
            .flex_shrink_0()
            .rounded_full()
            .bg(match outcome {
                Outcome::Delivered(_) => tw::EMERALD_500.hsla(),
                Outcome::Stopped(_) => colors.destructive,
                _ => colors.muted_foreground.opacity(0.4),
            })
            .into_any_element(),
    };
    let done = batch.stage == Stage::Done;
    let buttons: Vec<AnyElement> = match &item.outcome {
        Outcome::Delivered(Some((number, Some(url)))) => {
            let url = url.clone();
            let label = cx.t_with(
                "codeColumn.projects.batch.openRequest",
                &Args::default()
                    .with("label", item.project.delivery.request_label)
                    .with("number", number.to_string()),
            );
            vec![
                small("open", index, label)
                    .on_click(move |_, _, cx| cx.open_url(&url))
                    .into_any_element(),
            ]
        }
        Outcome::Stopped(_) if done => vec![
            small("see", index, cx.t("codeColumn.projects.batch.seeChanges"))
                .on_click(cx.listener(move |column, _, _, cx| column.see_batch_project(index, cx)))
                .into_any_element(),
            small("retry", index, cx.t("codeColumn.projects.batch.retry"))
                .on_click(cx.listener(move |column, _, _, cx| column.retry_in_batch(index, cx)))
                .into_any_element(),
        ],
        _ => Vec::new(),
    };
    card(cx)
        .child(
            line()
                .child(mark)
                .children(identity(item))
                .child(div().flex_1())
                .children(buttons),
        )
        .child(note(outcome_text(item, cx), cx))
        .into_any_element()
}

fn header(batch: &Batch, cx: &mut Context<CodeColumn>) -> AnyElement {
    match batch.stage {
        Stage::Review => dialog_header(
            cx.t_with(
                "codeColumn.projects.batch.title",
                &Args::count(batch.items.len() as i64),
            ),
            Some(cx.t("codeColumn.projects.batch.description")),
            cx,
        ),
        Stage::Running => dialog_header(
            cx.t_with(
                "codeColumn.projects.batch.title",
                &Args::count(batch.items.len() as i64),
            ),
            Some(cx.t("codeColumn.projects.batch.runningAll")),
            cx,
        ),
        Stage::Done => {
            let count = |delivered: bool| {
                batch
                    .items
                    .iter()
                    .filter(|item| matches!(item.outcome, Outcome::Delivered(_)) == delivered)
                    .count()
            };
            let (delivered, stopped) = (count(true), count(false));
            let parts: Vec<String> = [("delivered", delivered), ("stopped", stopped)]
                .into_iter()
                .filter(|(_, count)| *count > 0)
                .map(|(key, count)| {
                    cx.t_with(
                        &format!("codeColumn.projects.batch.{key}"),
                        &Args::count(count as i64),
                    )
                    .to_string()
                })
                .collect();
            let kept =
                (delivered > 0 && stopped > 0).then(|| cx.t("codeColumn.projects.batch.kept"));
            dialog_header(parts.join(", "), kept, cx)
        }
    }
}

pub(in crate::screens::code_column) fn batch_dialog(
    column: &CodeColumn,
    window: &Window,
    cx: &mut Context<CodeColumn>,
) -> Option<AnyElement> {
    let batch = column.projects.batch.as_ref()?;
    let header = header(batch, cx);
    let cards: Vec<AnyElement> = (0..batch.items.len())
        .map(|index| match batch.stage {
            Stage::Review => review_card(batch, index, window, cx),
            _ => result_card(batch, index, cx),
        })
        .collect();
    let running = batch.stage == Stage::Running;
    let close_label = if batch.stage == Stage::Done {
        cx.t("codeColumn.projects.batch.close")
    } else {
        cx.t("codeColumn.projects.batch.cancel")
    };
    let mut buttons = vec![
        Button::new("batch-close")
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Default)
            .disabled(running)
            .child(close_label)
            .on_click(cx.listener(|column, _, _, cx| column.close_batch(cx)))
            .into_any_element(),
    ];
    if batch.stage != Stage::Done {
        buttons.push(
            Button::new("batch-run")
                .size(ButtonSize::Default)
                .disabled(running || !batch.ready(cx))
                .when(running, |button| {
                    button.child(spinner("batch-run-spin", 12.0))
                })
                .child(cx.t_with(
                    "codeColumn.projects.deliver",
                    &Args::count(batch.picked() as i64),
                ))
                .on_click(cx.listener(|column, _, _, cx| column.run_batch(cx)))
                .into_any_element(),
        );
    }
    let footer = dialog_footer(buttons, cx);
    let close = cx.entity().downgrade();
    Some(
        Dialog::new("batch-dialog", move |_: &mut Window, cx| {
            let _ = close.update(cx, |column, cx| column.close_batch(cx));
        })
        .max_width(600.0)
        .gap(0.0)
        .child(header)
        .child(
            div()
                .id("batch-cards")
                .flex()
                .flex_col()
                .gap(px(10.0))
                .max_h(px(420.0))
                .overflow_y_scroll()
                .py(px(14.0))
                .children(cards),
        )
        .child(footer)
        .into_any_element(),
    )
}
