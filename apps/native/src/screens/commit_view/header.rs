//! The commit's header: subject, body, who and when, the hash (copied on
//! a click), its parents (each opens), refs, its size; then the actions and
//! the ⋯ menu (a branch here, copy hash or message, the forge's page).

use dcc_core::domain::git_history::{CommitAction, GitRefKind};
use gpui::{AnyElement, Context, FontWeight, SharedString, Window, div, prelude::*, px};

use super::actions::short;
use super::{CommitView, Load};
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::theme::color::oklch;
use crate::ui::{Icon, Menu, MenuEntry, MenuItem, spinner};

/// A bordered button of the view; `primary` fills it.
pub(super) fn button(
    id: impl Into<gpui::ElementId>,
    icon: Option<&'static str>,
    label: SharedString,
    primary: bool,
    cx: &mut Context<CommitView>,
) -> gpui::Stateful<gpui::Div> {
    let colors = cx.theme().colors.clone();
    let hover = if primary {
        colors.primary.opacity(0.9)
    } else {
        colors.muted.opacity(0.6)
    };
    div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(5.0))
        .h(px(26.0))
        .px(px(10.0))
        .rounded(px(8.0))
        .border_1()
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .map(|button| {
            if primary {
                button
                    .border_color(gpui::transparent_black())
                    .bg(colors.primary)
                    .text_color(colors.primary_foreground)
            } else {
                button
                    .border_color(colors.border)
                    .bg(colors.card)
                    .text_color(colors.foreground)
            }
        })
        .hover(move |style| style.bg(hover))
        .when_some(icon, |button, icon| {
            button.child(Icon::new(icon).size(13.0).stroke(2.0))
        })
        .child(label)
}

/// The author's initial on a color picked from the name.
/// The author's GitHub picture, or the initial on a color of the name.
fn avatar(name: &str, picture: Option<std::sync::Arc<gpui::Image>>) -> AnyElement {
    let initial = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".into());
    let hue = crate::project::seed_hash(name) % 360;
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(20.0))
        .rounded_full()
        .bg(oklch(0.6, 0.12, hue as f32))
        .text_color(gpui::white())
        .text_size(px(10.0))
        .font_weight(FontWeight::SEMIBOLD)
        .overflow_hidden()
        .map(|face| match picture {
            Some(image) => face.child(gpui::img(image).size_full().rounded_full()),
            None => face.child(initial),
        })
        .into_any_element()
}

fn when(at: i64, english: bool) -> String {
    let Some(date) = chrono::DateTime::from_timestamp(at, 0) else {
        return String::new();
    };
    let local = date.with_timezone(&chrono::Local);
    let now = chrono::Utc::now().timestamp_millis();
    let ago = crate::data::time::relative_time(at * 1000, now, english);
    let day = if english {
        local.format("%b %-d, %H:%M").to_string()
    } else {
        local.format("%d/%m/%Y, %H:%M").to_string()
    };
    format!("{day} · {ago}")
}

fn more_menu(view: &CommitView, cx: &mut Context<CommitView>) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let entity = cx.entity().downgrade();
    let url = view.web_url.clone();
    let labels = (
        cx.t("commitView.createBranch"),
        cx.t("commitView.copyHash"),
        cx.t("commitView.copyMessage"),
        cx.t("commitView.openOnForge"),
    );
    let hover = colors.muted.opacity(0.6);
    let muted = colors.muted_foreground;
    Menu::dropdown(
        "commit-more",
        move |_| {
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(26.0))
                .rounded(px(8.0))
                .text_color(muted)
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .child(Icon::new("ellipsis").size(14.0).stroke(2.0))
                .into_any_element()
        },
        move |_, _| {
            let act = |f: fn(&mut CommitView, &mut Window, &mut Context<CommitView>)| {
                let entity = entity.clone();
                move |window: &mut Window, cx: &mut gpui::App| {
                    let _ = entity.update(cx, |view, cx| f(view, window, cx));
                }
            };
            let mut entries: Vec<MenuEntry> = vec![
                MenuItem::new(labels.0.clone(), act(|v, w, cx| v.ask_branch(w, cx)))
                    .icon(Icon::new("git-branch").size(14.0))
                    .into(),
                MenuEntry::Separator,
                MenuItem::new(labels.1.clone(), act(|v, _, cx| v.copy_hash(cx)))
                    .icon(Icon::new("copy").size(14.0))
                    .into(),
                MenuItem::new(labels.2.clone(), act(|v, _, cx| v.copy_message(cx)))
                    .icon(Icon::new("copy").size(14.0))
                    .into(),
            ];
            if let Some(url) = url.clone() {
                entries.push(MenuEntry::Separator);
                entries.push(
                    MenuItem::new(labels.3.clone(), move |_, cx| cx.open_url(&url))
                        .icon(Icon::new("external-link").size(14.0))
                        .into(),
                );
            }
            entries
        },
    )
    .align(crate::ui::MenuAlign::End)
    .min_width(210.0)
    .into_any_element()
}

pub(super) fn header(
    view: &mut CommitView,
    _window: &mut Window,
    cx: &mut Context<CommitView>,
) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let shell = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .px(px(18.0))
        .pt(px(14.0))
        .pb(px(12.0))
        .border_b_1()
        .border_color(colors.border);
    let detail = match &view.detail {
        Load::Loading => {
            return shell
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .text_size(px(12.0))
                .text_color(colors.muted_foreground)
                .child(spinner("commit-loading", 14.0))
                .child(cx.t("commitView.loading"))
                .into_any_element();
        }
        Load::Failed(error) => {
            return shell
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .child(cx.t("commitView.failed")),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_family(cx.theme().fonts.mono.clone())
                        .text_color(colors.muted_foreground)
                        .child(error.clone()),
                )
                .into_any_element();
        }
        Load::Ready(detail) => detail.clone(),
    };
    let english = matches!(
        cx.global::<crate::i18n::I18n>().locale(),
        crate::i18n::Locale::En
    );
    let commit = &detail.commit;
    let mono = cx.theme().fonts.mono.clone();
    let muted = colors.muted_foreground;
    let foreground = colors.foreground;
    let (additions, deletions) = detail.files.iter().fold((0, 0), |(a, d), file| {
        (
            a + file.additions.unwrap_or(0),
            d + file.deletions.unwrap_or(0),
        )
    });
    let size = cx.t_with(
        "commitView.size",
        &Args::count(detail.files.len() as i64)
            .with("additions", additions.to_string())
            .with("deletions", deletions.to_string()),
    );
    let picture =
        crate::data::commit_avatars::author_avatar(&view.place, &commit.email, &commit.sha, cx);
    let mut meta = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(12.0))
        .text_size(px(12.0))
        .text_color(muted)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(avatar(&commit.author, picture))
                .child(div().text_color(foreground).child(commit.author.clone())),
        )
        .child(when(commit.at, english))
        .child(
            div()
                .id("commit-sha")
                .flex()
                .items_center()
                .gap(px(4.0))
                .font_family(mono.clone())
                .cursor_pointer()
                .hover(move |style| style.text_color(foreground))
                .on_click(cx.listener(|view, _, _, cx| view.copy_hash(cx)))
                .child(short(&commit.sha))
                .child(Icon::new("copy").size(11.0).stroke(2.0)),
        );
    for (index, parent) in commit.parents.iter().enumerate() {
        let sha = parent.clone();
        meta = meta.child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(cx.t("commitView.parent"))
                .child(
                    div()
                        .id(("commit-parent", index))
                        .font_family(mono.clone())
                        .underline()
                        .cursor_pointer()
                        .hover(move |style| style.text_color(foreground))
                        .on_click(cx.listener(move |view, _, _, cx| view.show(sha.clone(), cx)))
                        .child(short(parent)),
                ),
        );
    }
    for git_ref in commit
        .refs
        .iter()
        .filter(|r| !(r.kind == GitRefKind::Head && r.name == "HEAD"))
    {
        meta = meta.child(
            div()
                .flex()
                .items_center()
                .gap(px(3.0))
                .h(px(18.0))
                .px(px(6.0))
                .rounded(px(5.0))
                .border_1()
                .border_color(colors.border)
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .when(git_ref.kind == GitRefKind::Tag, |chip| {
                    chip.child(Icon::new("tag").size(10.0).stroke(2.0))
                })
                .child(git_ref.name.clone()),
        );
    }
    meta = meta.child(size);
    let actions = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .mt(px(12.0))
        .child(
            button(
                "commit-new-task",
                Some("plus"),
                cx.t("commitView.newTask"),
                false,
                cx,
            )
            .on_click(cx.listener(|view, _, _, cx| view.new_task(cx))),
        )
        .child(
            button(
                "commit-cherry-pick",
                Some("arrow-down"),
                cx.t("commitView.cherryPick"),
                false,
                cx,
            )
            .on_click(cx.listener(|view, _, _, cx| view.ask(CommitAction::CherryPick, cx))),
        )
        .child(
            button(
                "commit-revert",
                Some("undo-2"),
                cx.t("commitView.revert"),
                false,
                cx,
            )
            .on_click(cx.listener(|view, _, _, cx| view.ask(CommitAction::Revert, cx))),
        )
        // ⋯ wraps with the last button, never alone on a line.
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    button(
                        "commit-ask-agent",
                        Some("sparkles"),
                        cx.t("commitView.askAgent"),
                        false,
                        cx,
                    )
                    .on_click(cx.listener(|view, _, _, cx| view.ask_agent(cx))),
                )
                .child(more_menu(view, cx)),
        );
    let body = detail.body.trim().to_string();
    shell
        .child(
            div()
                .mb(px(4.0))
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(commit.subject.clone()),
        )
        .when(!body.is_empty(), |head| {
            head.child(
                // A long message scrolls inside its box.
                div()
                    .id("commit-body")
                    .debug_selector(|| "commit-body".into())
                    .mb(px(10.0))
                    .max_w(px(760.0))
                    .max_h(px(160.0))
                    .overflow_y_scroll()
                    .track_scroll(&view.body_scroll)
                    .text_size(px(12.5))
                    .text_color(muted)
                    .child(body),
            )
        })
        .child(meta)
        .child(actions)
        .into_any_element()
}
