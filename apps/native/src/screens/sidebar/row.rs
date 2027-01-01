//! One task in the list (`WorkspaceRailRowItem`): the project glyph, the
//! title with its markers, and the state line under it.

use gpui::{App, ClickEvent, Context, Hsla, SharedString, Window, div, prelude::*, px};

use std::time::Duration;

use super::identity_card::{self, CardInput};
use super::row_actions::{self, ROW_GROUP};
use super::row_status::{RowContext, status};
use super::{Sidebar, meta_chips};
use crate::data::tasks::path_leaf;
use crate::i18n::Translate;
use crate::project::{ProjectGlyph, ProviderIcon};
use crate::theme::ActiveTheme;
use crate::theme::color::mix_oklab;
use crate::ui::tooltip::{Align, Side, Surface};
use crate::ui::{Icon, Tooltip, tabular_nums};

/// `.workspace-row-selected` (`--workspace-sidebar-selected-bg`).
pub fn selected_background(cx: &App) -> Hsla {
    let colors = &cx.theme().colors;
    mix_oklab(colors.sidebar_accent, 0.985, colors.sidebar_foreground)
}

pub fn render(
    sidebar: &Sidebar,
    task_id: &str,
    compact: bool,
    cx: &mut Context<Sidebar>,
) -> gpui::AnyElement {
    let Some(task) = sidebar.state.task(task_id) else {
        return div().into_any_element();
    };
    let activity = sidebar.state.data.activities.get(task_id);
    let project = sidebar.project_for(task).cloned();
    let selected = sidebar.state.selected_task_id.as_deref() == Some(task_id);
    let selectable = task.status.is_selectable();
    let running = activity.is_some_and(|activity| activity.is_running());
    let unseen = sidebar.unseen_results.contains(task_id);
    let title = task.display_title();
    let several = task.members.len() > 1;
    let conversation = task.is_conversation();
    let names = several.then(|| {
        let names: Vec<&str> = task
            .members
            .iter()
            .map(|member| member.project_name.as_str())
            .collect();
        names.join(", ")
    });
    let project_name = names
        .or_else(|| project.as_ref().map(|project| project.display_name.clone()))
        .or_else(|| path_leaf(&task.root_path))
        .filter(|_| !conversation);
    // A task of another machine: where it runs comes first, never cut
    // (`docs/mockups/tarefa-na-maquina.html`, screen 1, local).
    let place = crate::data::machine_places::of_path(&task.root_path).map(|(_, place)| place);
    // Its machine does not answer: its last list shows, dimmed, and says so
    // where the row's time would be (`docs/mockups/maquina-fora-do-ar.html`).
    let away = place
        .as_ref()
        .filter(|place| !place.connected)
        .map(|place| place.connecting);
    let provider = sidebar.state.data.provider_ids.get(task_id).cloned();
    let git = sidebar.state.row_git(task);
    let state_line = status(
        &RowContext {
            task,
            activity,
            git: &git,
            pending_reviews: sidebar.state.pending_reviews(task_id),
            unseen_result: unseen,
            compact,
            now_ms: sidebar.state.now_ms,
            away: away.is_some(),
        },
        cx,
    );
    let chips = git.meta.as_ref().map(|meta| meta_chips::render(meta, cx));
    // A task from an issue says so until it has a pull request.
    let issue = sidebar
        .state
        .data
        .issue_numbers
        .get(task_id)
        .copied()
        .filter(|_| {
            git.meta
                .as_ref()
                .is_none_or(|meta| meta.pr_number.is_none())
        });
    let pinned = task.pinned_at.is_some();
    let terminals = sidebar.active_terminals(task_id);
    let in_browser = sidebar.agent_in_browser(task_id);

    let pending = sidebar.pending.contains_key(task_id);
    let actions = row_actions::render(sidebar, task, cx);
    let theme = cx.theme();
    let colors = &theme.colors;
    let hover = colors.foreground.opacity(0.05);
    let active_background = colors.foreground.opacity(0.08);
    let muted = colors.muted_foreground;
    let id = task_id.to_string();
    let agent = sidebar.task_agent(task_id).cloned();
    let agent_step = running && sidebar.mascot_frame;

    let glyph = match &project {
        _ if conversation => crate::project::conversation_tile(18.0, cx),
        Some(project) => ProjectGlyph::new(
            project.icon.as_deref(),
            project.color.as_deref(),
            Some(&project.root_path),
        )
        .tile(18.0)
        .moving(running && sidebar.mascot_frame)
        .into_any_element(),
        None => avatar(&title, &task.name, provider.as_deref(), cx).into_any_element(),
    };
    let glyph = div()
        .when(away.is_some(), |glyph| glyph.opacity(AWAY_DIM))
        .child(glyph)
        .into_any_element();

    let renaming = sidebar
        .renaming
        .as_ref()
        .filter(|rename| rename.task_id == task_id);
    let title_element = match renaming {
        Some(rename) => rename_field(rename, cx),
        None => div()
            .min_w_0()
            .truncate()
            .font_weight(gpui::FontWeight::MEDIUM)
            .line_height(px(20.0))
            .text_color(colors.foreground)
            .when(away.is_some(), |title| title.opacity(AWAY_DIM))
            .child(title.clone())
            .into_any_element(),
    };
    let inset = row_actions::title_inset(task);
    let renaming_now = renaming.is_some();
    let title_line = div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(6.0))
        .group_hover(ROW_GROUP, move |style| style.pr(px(inset)))
        .when(renaming.is_some(), |line| line.pr(px(inset)))
        .child(title_element)
        .when(pinned, |line| {
            line.child(
                Icon::new("pin")
                    .size(12.0)
                    .stroke(1.9)
                    .rotate(-12.0)
                    .color(muted.opacity(0.65)),
            )
        })
        .when(in_browser || terminals > 0, |line| {
            line.child(
                div()
                    .ml_auto()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(4.0))
                    .when(in_browser, |pills| {
                        pills.child(super::browser_badge::render(task_id, cx))
                    })
                    .when(terminals > 0, |pills| {
                        pills.child(terminal_badge(task_id, terminals, cx))
                    }),
            )
        });
    let title_line = match away {
        Some(connecting) => title_line.child(away_label(task_id, connecting, muted, cx)),
        None => title_line,
    };

    let detail_line = div()
        .mt(px(1.0))
        .flex()
        .min_w_0()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .debug_selector(|| "task-row-detail".into())
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(4.0))
                .overflow_hidden()
                .text_size(px(10.5))
                .line_height(px(16.0))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(muted)
                // Without a project, that comes first, then where it runs.
                .when(conversation, |line| {
                    line.child(
                        div()
                            .debug_selector(|| "task-row-no-project".into())
                            .flex_shrink_0()
                            .child(cx.t("noProject.label")),
                    )
                    .child(div().flex_shrink_0().opacity(0.4).child("·"))
                })
                .when_some(place, |line, place| {
                    let short = crate::data::machine_places::short(&place.name);
                    line.child(
                        crate::ui::machine_place::machine_tag(&place, short, 10.5, cx)
                            .debug_selector(|| "task-row-machine".into()),
                    )
                    .child(div().flex_shrink_0().opacity(0.4).child("·"))
                })
                .when(several, |line| {
                    line.child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(2.0))
                            .text_color(colors.foreground)
                            .font_features(tabular_nums())
                            .child(Icon::new("layers").size(11.0))
                            .child(task.members.len().to_string()),
                    )
                })
                .when_some(project_name, |line, name| {
                    line.child(
                        div()
                            .min_w(px(40.0))
                            .when(!several, |name| name.max_w(gpui::relative(0.45)))
                            // Several names are cut before the state is.
                            .flex_shrink(if several { 1000.0 } else { 1.0 })
                            .truncate()
                            .child(SharedString::from(name)),
                    )
                    .child(div().flex_shrink_0().opacity(0.4).child("·"))
                })
                .when_some(issue, |line, number| {
                    line.child(
                        div()
                            .flex_shrink_0()
                            .debug_selector(|| "task-row-issue".into())
                            .child(SharedString::from(format!("Issue #{number}"))),
                    )
                    .child(div().flex_shrink_0().opacity(0.4).child("·"))
                })
                // Who ran it: the provider and, when an agent opened the
                // task or works in it, the agent's mascot beside it.
                .children(super::agent_badge::runner(
                    provider
                        .as_deref()
                        .map(|provider| ProviderIcon::new(provider).size(11.0).opacity(0.75)),
                    task_id,
                    agent,
                    agent_step,
                    cx,
                ))
                .children(state_line.map(|state| div().min_w_0().child(state))),
        )
        .children(chips);

    let body = div()
        .flex_1()
        .min_w_0()
        .child(title_line)
        .child(detail_line);
    let entity = cx.entity().downgrade();
    let card_task = task_id.to_string();
    let identity = Tooltip::new(
        SharedString::from(format!("identity-{task_id}")),
        body,
        move |_, cx| {
            entity
                .update(cx, |sidebar, cx| identity_card_for(sidebar, &card_task, cx))
                .unwrap_or_else(|_| div().into_any_element())
        },
    )
    .side(Side::Right)
    .align(Align::Start)
    .offset(10.0)
    .delay(Duration::from_millis(450))
    .surface(Surface::Card)
    .fill()
    .enabled(!renaming_now);

    let card = div()
        .id(SharedString::from(format!("task-{task_id}")))
        .relative()
        .px(px(10.0))
        .py(px(6.0))
        .rounded(theme.radius.control)
        .cursor_pointer()
        .text_size(px(13.0))
        .text_color(if selected {
            colors.sidebar_foreground
        } else {
            colors.foreground.opacity(0.8)
        })
        .when(selected, |card| card.bg(active_background))
        .when(!selected, |card| card.hover(move |style| style.bg(hover)))
        .group(ROW_GROUP)
        // `cn` keeps the last of the two: pending wins.
        .when(pending, |card| card.opacity(0.6))
        .when(!pending && !selectable && !selected, |card| {
            card.opacity(0.5)
        })
        .on_click(
            cx.listener(move |this, _: &ClickEvent, _: &mut Window, cx| this.open_task(&id, cx)),
        )
        .child(
            div()
                .flex()
                .min_w_0()
                .items_start()
                .gap(px(8.0))
                .child(div().mt(px(2.0)).flex_shrink_0().child(glyph))
                .child(identity),
        )
        .child(actions);
    // "N rodando" landed here: the card glows once.
    let flash = sidebar
        .task_flash
        .as_ref()
        .filter(|flash| flash.target == task_id)
        .map(|flash| flash.turn);
    let card = match flash {
        Some(turn) => super::arrival::mark(
            card,
            format!("task-flash-{task_id}"),
            turn,
            colors.foreground,
        ),
        None => card.into_any_element(),
    };
    let element = div()
        .pl(px(12.0))
        .pr(px(4.0))
        .child(card)
        .into_any_element();
    super::project_menu::wrap(task, pending, project.as_ref(), element, cx)
}

/// The hover card (`WorkspaceIdentityCard`), built when it opens.
fn identity_card_for(
    sidebar: &Sidebar,
    task_id: &str,
    cx: &mut Context<Sidebar>,
) -> gpui::AnyElement {
    let Some(task) = sidebar.state.task(task_id) else {
        return div().into_any_element();
    };
    let git = sidebar.state.row_git(task);
    identity_card::render(
        CardInput {
            task,
            project: sidebar.project_for(task),
            activity: sidebar.state.data.activities.get(task_id),
            current_branch: &git.current_branch,
            now_ms: sidebar.state.now_ms,
        },
        cx,
    )
}

/// The inline rename field (`h-6 rounded border-ring/60 ring-2 ring-ring/15`).
fn rename_field(rename: &super::actions::Rename, cx: &App) -> gpui::AnyElement {
    let colors = &cx.theme().colors;
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .h(px(24.0))
        .px(px(6.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(colors.ring.opacity(0.6))
        .bg(colors.background)
        .shadow(vec![gpui::BoxShadow {
            color: colors.ring.opacity(0.15),
            offset: gpui::point(px(0.0), px(0.0)),
            blur_radius: px(0.0),
            spread_radius: px(2.0),
            inset: false,
        }])
        .text_size(px(12.0))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(colors.foreground)
        .when(rename.busy, |field| field.opacity(0.6))
        // Typing and clicking in the field never open the task.
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(rename.input.clone())
        .into_any_element()
}

/// `WorkspaceRailAvatar`: a task outside any known project shows its
/// provider, or its initials.
pub(super) fn avatar(
    title: &str,
    name: &str,
    provider: Option<&str>,
    cx: &App,
) -> impl IntoElement {
    let colors = &cx.theme().colors;
    div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(20.0))
        .rounded(cx.theme().radius.md)
        .bg(colors.accent.opacity(0.7))
        .border_1()
        .border_color(colors.border.opacity(0.6))
        .text_size(px(8.5))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(colors.foreground)
        .map(|tile| match provider {
            Some(provider) => tile.child(ProviderIcon::new(provider).size(14.0)),
            None => tile.child(SharedString::from(initials(if name.is_empty() {
                title
            } else {
                name
            }))),
        })
}

/// `initialsFromWorkspaceLabel`
pub fn initials(label: &str) -> String {
    if label.trim().is_empty() {
        return "WS".into();
    }
    let parts: Vec<&str> = label
        .split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() >= 2 {
        return parts[..2]
            .iter()
            .filter_map(|part| part.chars().next())
            .map(|character| character.to_ascii_uppercase())
            .collect();
    }
    let letters: String = label
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(2)
        .collect::<String>()
        .to_uppercase();
    if letters.is_empty() {
        "WS".into()
    } else {
        letters
    }
}

/// The sky pill of programs running in the task's terminals.
fn terminal_badge(task_id: &str, count: usize, cx: &App) -> gpui::AnyElement {
    let text = crate::i18n::Translate::t_with(
        cx,
        "sidebar.activeTerminals",
        &crate::i18n::Args::count(count as i64),
    );
    super::browser_badge::pill(
        SharedString::from(format!("sidebar-terminals-{task_id}")),
        "sidebar-active-terminals",
        "square-terminal",
        Some(count),
        text,
        cx,
    )
}

#[cfg(test)]
mod tests {
    use super::initials;

    #[test]
    fn initials_match_the_desktop() {
        assert_eq!(initials("Update Gateway upay"), "UG");
        assert_eq!(initials("dcc"), "DC");
        assert_eq!(initials("  "), "WS");
        assert_eq!(initials("ção"), "O");
    }
}

/// How much a row of a machine that does not answer is dimmed.
const AWAY_DIM: f32 = 0.55;

/// "Fora do ar" with the plug, or "Conectando…" turning, at the row's end.
fn away_label(task_id: &str, connecting: bool, muted: Hsla, cx: &App) -> gpui::AnyElement {
    let (mark, text) = if connecting {
        (
            crate::ui::spinner(
                SharedString::from(format!("row-connecting-{task_id}")),
                11.0,
            )
            .into_any_element(),
            cx.t("sidebar.machineConnecting"),
        )
    } else {
        (
            Icon::new("plug-off")
                .size(12.0)
                .stroke(1.8)
                .into_any_element(),
            cx.t("sidebar.machineAway"),
        )
    };
    div()
        .ml_auto()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(4.0))
        .text_size(px(11.0))
        .text_color(muted)
        .debug_selector(|| "task-row-away".into())
        .child(mark)
        .child(text)
        .into_any_element()
}
