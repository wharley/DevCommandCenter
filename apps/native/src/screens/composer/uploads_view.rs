//! The rows over the field while files go to the task's machine, and the
//! line under the text of a message that waits for them (`uploads`).

use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px, relative};

use super::Composer;
use crate::data::machine_files::{Going, State};
use crate::data::machine_places;
use crate::i18n::{Args, I18n, Locale, Translate};
use crate::theme::ActiveTheme;
use crate::ui::Icon;

fn machine(composer: &Composer) -> String {
    let id = composer.uploads.machine().unwrap_or_default();
    machine_places::short(&machine_places::of_machine(id).name)
}

/// "128 MB", "1,4 GB": decimal units, as the Finder says them.
fn size(bytes: u64, locale: Locale) -> (String, &'static str) {
    let (value, unit) = match bytes {
        999_500_000.. => (bytes as f64 / 1e9, "GB"),
        1_000_000.. => (bytes as f64 / 1e6, "MB"),
        _ => ((bytes as f64 / 1e3).ceil(), "KB"),
    };
    let text = if unit == "GB" {
        let text = format!("{value:.1}");
        text.strip_suffix(".0").unwrap_or(&text).to_string()
    } else {
        format!("{value:.0}")
    };
    let text = match locale {
        Locale::PtBr => text.replace('.', ","),
        Locale::En => text,
    };
    (text, unit)
}

/// "42 de 128 MB": the unit once when both have it.
fn progress(file: &Going, cx: &gpui::App) -> String {
    let locale = cx.global::<I18n>().locale();
    let (total, unit) = size(file.total, locale);
    let (done, done_unit) = if file.sent == 0 {
        ("0".to_string(), unit)
    } else {
        size(file.sent, locale)
    };
    let done = if done_unit == unit {
        done
    } else {
        format!("{done} {done_unit}")
    };
    let args = Args::default()
        .with("done", done)
        .with("total", format!("{total} {unit}"));
    cx.t_with("composer.uploads.progress", &args).to_string()
}

fn time(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{} s", seconds.max(1)),
        60..3600 => format!("{} min", seconds.div_ceil(60)),
        _ => format!("{} h {} min", seconds / 3600, seconds % 3600 / 60),
    }
}

fn why(file: &Going, machine: String, cx: &gpui::App) -> SharedString {
    let key = match file.code.as_deref().unwrap_or_default() {
        code @ ("too_large" | "no_space" | "outdated" | "folder" | "unreadable" | "changed") => {
            code
        }
        _ => "refused",
    };
    let (value, unit) = size(file.total, cx.global::<I18n>().locale());
    let args = Args::default()
        .with("machine", machine)
        .with("size", format!("{value} {unit}"));
    cx.t_with(&format!("composer.uploads.{key}"), &args)
}

fn row(index: usize, file: &Going, machine: String, cx: &mut Context<Composer>) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let name = std::path::Path::new(&file.file)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    let video = crate::ui::text_area::is_video(&file.file);
    let failed = file.state == State::Failed;
    let away = file.state == State::Away;
    let (mark, said): (Option<&'static str>, SharedString) = if failed {
        (Some("triangle-alert"), why(file, machine, cx))
    } else if away {
        let args = Args::default()
            .with("machine", machine)
            .with("progress", progress(file, cx));
        (Some("plug-off"), cx.t_with("composer.uploads.away", &args))
    } else {
        let left = file.seconds_left.map(|left| format!(" · {}", time(left)));
        let said = format!("{}{}", progress(file, cx), left.unwrap_or_default());
        (None, said.into())
    };
    let out = file.file.clone();
    let remove = cx.listener(
        move |composer: &mut Composer, _: &gpui::ClickEvent, _, cx| composer.remove_file(&out, cx),
    );
    let button = div()
        .id(SharedString::from(format!(
            "composer-upload-remove-{index}"
        )))
        .debug_selector(move || format!("composer-upload-remove-{index}"))
        .flex_shrink_0()
        .cursor_pointer()
        .on_click(remove);
    let button = if failed {
        button
            .font_weight(FontWeight::MEDIUM)
            .text_color(colors.foreground)
            .child(cx.t("composer.uploads.remove"))
            .into_any_element()
    } else {
        let hover = colors.foreground;
        crate::ui::Tooltip::text(
            SharedString::from(format!("composer-upload-tip-{index}")),
            button
                .flex()
                .size(px(18.0))
                .items_center()
                .justify_center()
                .text_color(colors.muted_foreground)
                .hover(move |style| style.text_color(hover))
                .child(Icon::new("x").size(12.0).stroke(1.7)),
            cx.t("composer.uploads.cancel"),
        )
        .into_any_element()
    };
    let done = if file.total == 0 {
        1.0
    } else {
        (file.sent as f32 / file.total as f32).clamp(0.0, 1.0)
    };
    div()
        .debug_selector(move || format!("composer-upload-{index}"))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(7.0))
                .text_size(px(12.0))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(colors.muted_foreground)
                        .child(
                            Icon::new(if video { "video" } else { "file" })
                                .size(14.0)
                                .stroke(1.7),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.foreground)
                        .child(name),
                )
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(5.0))
                        .text_color(if failed {
                            colors.destructive
                        } else {
                            colors.muted_foreground
                        })
                        .children(mark.map(|mark| Icon::new(mark).size(12.0).stroke(1.7)))
                        .child(said),
                )
                .child(button),
        )
        .when(!failed, |row| {
            row.child(
                div()
                    .h(px(3.0))
                    .w_full()
                    .rounded_full()
                    .bg(colors.muted)
                    .child(div().h_full().w(relative(done)).rounded_full().bg(if away {
                        colors.muted_foreground
                    } else {
                        colors.info
                    })),
            )
        })
        .into_any_element()
}

/// The top of the composer's card, down to its own line.
pub(super) fn strip(
    composer: &Composer,
    padding: f32,
    cx: &mut Context<Composer>,
) -> Option<AnyElement> {
    let shown: Vec<Going> = composer.uploads.shown().into_iter().cloned().collect();
    if shown.is_empty() {
        return None;
    }
    let colors = cx.theme().colors.clone();
    let machine = machine(composer);
    let (queued, rows): (Vec<Going>, Vec<Going>) =
        (shown.into_iter()).partition(|file| file.state == State::Queued);
    Some(
        div()
            .debug_selector(|| "composer-uploads".into())
            .mx(px(-padding))
            .mb(px(9.0))
            .px(px(padding))
            .pb(px(9.0))
            .border_b_1()
            .border_color(colors.border)
            .flex()
            .flex_col()
            .gap(px(9.0))
            .children(
                (rows.iter().enumerate())
                    .map(|(index, file)| row(index, file, machine.clone(), cx))
                    .collect::<Vec<_>>(),
            )
            .when(!queued.is_empty(), |strip| {
                strip.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(colors.muted_foreground)
                        .child(
                            cx.t_with("composer.uploads.more", &Args::count(queued.len() as i64)),
                        ),
                )
            })
            .into_any_element(),
    )
}

/// "A mensagem sai assim que o arquivo chegar na VPS."
pub(super) fn waiting_note(composer: &Composer, cx: &gpui::App) -> Option<AnyElement> {
    if !composer.waiting() {
        return None;
    }
    let files = composer.uploads.left().max(1);
    let args = Args::count(files as i64).with("machine", machine(composer));
    Some(
        div()
            .debug_selector(|| "composer-uploads-waiting".into())
            .mt(px(2.0))
            .text_size(px(11.5))
            .text_color(cx.theme().colors.muted_foreground)
            .child(cx.t_with("composer.uploads.waiting", &args))
            .into_any_element(),
    )
}
