//! A3 on the rail: the worktree's dependencies cloned from the project's
//! checkout. A pill next to the port while it copies and for a few minutes
//! after ("Dependências prontas", or why not); the outcome stays as a line
//! in the "Worktree protegido" popover.

use dcc_core::domain::dependency_clone::{CloneKind, DependencyClone, SkipReason};
use gpui::{AnyElement, App, Context, SharedString, div, prelude::*, px};

use super::Composer;
use crate::data::conversation::ExecutionContext;
use crate::i18n::{Args, I18n, Locale, Translate};
use crate::theme::ActiveTheme;
use crate::theme::tailwind as tw;
use crate::ui::Icon;

/// How long the outcome stays on the rail.
const SHOWN_FOR: i64 = 10 * 60;
/// A copy still "running" after this died with the app: say nothing.
/// (a full copy on a server has four minutes).
const COPYING_GIVES_UP: i64 = 5 * 60;

/// The step, when it is worth reading at all.
fn state(context: &ExecutionContext, now: i64) -> Option<DependencyClone> {
    if !context.isolated {
        return None;
    }
    let state = DependencyClone::from_steps(&context.setup_report.as_ref()?.steps)?;
    match state {
        DependencyClone::Copying { at } if now - at > COPYING_GIVES_UP => None,
        state => Some(state),
    }
}

/// The step while it belongs on the rail.
fn on_rail(context: &ExecutionContext, now: i64) -> Option<DependencyClone> {
    state(context, now).filter(|state| now - state.at() < SHOWN_FOR)
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn seconds(millis: u64, locale: Locale) -> String {
    let text = format!("{:.1}", millis as f64 / 1000.0);
    match locale {
        Locale::PtBr => text.replace('.', ","),
        _ => text,
    }
}

/// The worktree's folder, as the sidebar would not name it otherwise.
fn folder_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

fn reason_key(reason: &SkipReason) -> &'static str {
    match reason {
        SkipReason::LockfileChanged => "lockfileChanged",
        SkipReason::OtherDisk => "otherDisk",
        SkipReason::TooSlow => "tooSlow",
        SkipReason::UnsafeLinks => "unsafeLinks",
        SkipReason::NoSpace => "noSpace",
    }
}

fn skipped_label(reason: &SkipReason, cx: &App) -> SharedString {
    let reason = cx.t(&format!(
        "composer.executionDock.deps.reason.{}",
        reason_key(reason)
    ));
    cx.t_with(
        "composer.executionDock.deps.skipped",
        &Args::default().with("reason", reason.to_string()),
    )
}

/// What the tooltip says: the main line and, below it, a quieter one.
fn hint(state: &DependencyClone, cx: &App) -> (SharedString, Option<SharedString>) {
    match state {
        DependencyClone::Copying { .. } => (cx.t("composer.executionDock.deps.copyingHint"), None),
        DependencyClone::Ready {
            folders,
            millis,
            from,
            kind,
            ..
        } => {
            let locale = cx.global::<I18n>().locale();
            let args = Args::count(*folders as i64).with("seconds", seconds(*millis, locale));
            // From another worktree: which one, by its folder.
            let (key, args) = match from.as_deref() {
                Some(from) => (
                    "composer.executionDock.deps.readyHintFrom",
                    args.with("folder", folder_name(from)),
                ),
                None => ("composer.executionDock.deps.readyHint", args),
            };
            let note = match kind {
                Some(CloneKind::Copy) => "composer.executionDock.deps.readyNoteCopy",
                Some(CloneKind::Reflink) => "composer.executionDock.deps.readyNoteReflink",
                Some(CloneKind::Apfs) => "composer.executionDock.deps.readyNoteApfs",
                None if cfg!(target_os = "macos") => "composer.executionDock.deps.readyNoteApfs",
                None => "composer.executionDock.deps.readyNoteReflink",
            };
            (cx.t_with(key, &args), Some(cx.t(note)))
        }
        DependencyClone::Skipped { reason, file, .. } => {
            let key = format!("composer.executionDock.deps.why.{}", reason_key(reason));
            let file = file.clone().unwrap_or_else(|| "lockfile".into());
            (
                cx.t_with(&key, &Args::default().with("file", file)),
                Some(cx.t("composer.executionDock.deps.installLater")),
            )
        }
    }
}

/// The pill next to the port.
pub(super) fn deps_chip(
    context: &ExecutionContext,
    cx: &mut Context<Composer>,
) -> Option<AnyElement> {
    let state = on_rail(context, now())?;
    let colors = cx.theme().colors.clone();
    let pill = div()
        .id("deps-chip")
        .debug_selector(|| "deps-chip".into())
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(5.0))
        .rounded(px(6.0))
        .px(px(7.0))
        .py(px(3.0));
    let pill = match &state {
        DependencyClone::Copying { .. } => pill
            .bg(colors.muted.opacity(0.6))
            .child(crate::ui::spinner("deps-spinner", 11.0))
            .child(cx.t("composer.executionDock.deps.copying")),
        DependencyClone::Ready { .. } => pill
            .bg(colors.muted.opacity(0.6))
            .text_color(colors.foreground)
            .child(
                Icon::new("package")
                    .size(13.0)
                    .color(tw::EMERALD_500.hsla()),
            )
            .child(cx.t("composer.executionDock.deps.ready")),
        DependencyClone::Skipped { reason, .. } => pill
            .border_1()
            .border_color(colors.border)
            .child(
                Icon::new("package")
                    .size(13.0)
                    .color(colors.muted_foreground),
            )
            .child(skipped_label(reason, cx)),
    };
    let (line, note) = hint(&state, cx);
    Some(
        crate::ui::Tooltip::new("deps-chip-tip", pill, move |_, _| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .min_w_0()
                .child(line.clone())
                .children(note.clone().map(|note| div().opacity(0.7).child(note)))
                .into_any_element()
        })
        .side(crate::ui::tooltip::Side::Top)
        .align(crate::ui::tooltip::Align::End)
        .into_any_element(),
    )
}

/// The line under "Worktree protegido" in the mode popover.
pub(super) fn popover_line(context: &ExecutionContext, cx: &App) -> Option<AnyElement> {
    let state = state(context, now())?;
    let colors = &cx.theme().colors;
    let (icon_color, text) = match &state {
        DependencyClone::Copying { .. } => (
            colors.muted_foreground,
            cx.t("composer.executionDock.deps.copying"),
        ),
        DependencyClone::Ready { millis, from, .. } => {
            let locale = cx.global::<I18n>().locale();
            let key = if from.is_some() {
                "composer.executionDock.deps.popoverReadyFrom"
            } else {
                "composer.executionDock.deps.popoverReady"
            };
            (
                tw::EMERALD_500.hsla(),
                cx.t_with(
                    key,
                    &Args::default().with("seconds", seconds(*millis, locale)),
                ),
            )
        }
        DependencyClone::Skipped { reason, .. } => {
            (colors.muted_foreground, skipped_label(reason, cx))
        }
    };
    Some(
        div()
            .mt(px(8.0))
            .pt(px(7.0))
            .border_t_1()
            .border_color(colors.border)
            .flex()
            .items_start()
            .gap(px(6.0))
            .text_size(px(10.0))
            .text_color(colors.foreground)
            .child(
                div()
                    .mt(px(1.0))
                    .child(Icon::new("package").size(12.0).color(icon_color)),
            )
            .child(div().flex_1().min_w_0().child(text))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::workspace::{WorkspaceSetupReport, WorkspaceSetupStatus};

    fn context(state: DependencyClone, isolated: bool) -> ExecutionContext {
        ExecutionContext {
            isolated,
            setup_report: Some(WorkspaceSetupReport {
                status: WorkspaceSetupStatus::Completed,
                steps: vec![state.step("/repo")],
                message: None,
            }),
            ..ExecutionContext::default()
        }
    }

    #[test]
    fn the_pill_shows_for_a_while_then_only_the_popover_keeps_it() {
        let ready = DependencyClone::Ready {
            folders: 3,
            millis: 2140,
            from: None,
            kind: None,
            at: 1_000,
        };
        let task = context(ready.clone(), true);
        assert_eq!(on_rail(&task, 1_000 + 60), Some(ready.clone()));
        assert_eq!(on_rail(&task, 1_000 + SHOWN_FOR + 1), None);
        assert_eq!(state(&task, 1_000 + SHOWN_FOR + 1), Some(ready.clone()));
        assert_eq!(on_rail(&context(ready, false), 1_000), None);
    }

    #[test]
    fn a_copy_that_never_finished_is_not_shown() {
        let copying = context(DependencyClone::Copying { at: 1_000 }, true);
        assert!(on_rail(&copying, 1_030).is_some());
        assert_eq!(state(&copying, 1_000 + COPYING_GIVES_UP + 1), None);
    }

    #[test]
    fn another_worktree_is_named_by_its_folder() {
        assert_eq!(folder_name("/w/.dcc-worktrees/main-536abd"), "main-536abd");
    }

    #[test]
    fn seconds_read_in_the_locale() {
        assert_eq!(seconds(2140, Locale::PtBr), "2,1");
        assert_eq!(seconds(2140, Locale::En), "2.1");
    }
}
