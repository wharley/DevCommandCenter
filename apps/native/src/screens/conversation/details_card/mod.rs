//! "Detalhes da tarefa" (T3's thread details card): in a wide window, what
//! the header and the composer's footer spread out — the delivery and its
//! next step, the changes, the project's port, the editor, the agents the
//! conversation started — sits in one card to the right of the
//! conversation, always in view. It shows only while the conversation
//! keeps `MIN_LANE` beside it; then those pieces leave the header and the
//! footer, so nothing shows twice. Narrower, everything stays as it was.

mod always_on;
pub(crate) mod delivery;
#[cfg(test)]
mod tests;

use gpui::{AnyElement, App, Context, FontWeight, SharedString, Stateful, div, prelude::*, px};

use crate::data::delegation_lineage::{children, is_active, parent, session_title, title};
use crate::i18n::{Args, Translate};
use crate::project::editor::EditorIcon;
use crate::project::{GlyphSize, ProjectGlyph, ProviderIcon};
use crate::screens::conversation::{ConversationEvent, ConversationView};
use crate::theme::ActiveTheme;

pub(crate) const CARD_WIDTH: f32 = 280.0;
/// The card and its gap to the window's edge.
pub(crate) const CARD_SPACE: f32 = CARD_WIDTH + 12.0;
/// The conversation keeps at least this much beside the card.
pub(crate) const MIN_LANE: f32 = 720.0;
/// Agents listed before the rest stay in the conversation's history.
const MAX_AGENTS: usize = 5;

/// Whether the card fits in an area `width` wide (the conversation and the
/// card together, measured each frame by `stage_probe`).
pub(crate) fn fits(width: f32) -> bool {
    width > 0.0 && width - CARD_SPACE >= MIN_LANE
}

/// A section's small capitals ("ENTREGA").
pub(crate) fn section_label(text: SharedString, cx: &App) -> AnyElement {
    div()
        .text_size(px(10.0))
        .line_height(px(16.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(cx.theme().colors.muted_foreground)
        .child(SharedString::from(text.to_uppercase()))
        .into_any_element()
}

/// A line of the card: its icon, its text and what goes at the end.
pub(crate) fn row(
    id: &'static str,
    icon: AnyElement,
    text: AnyElement,
    end: Option<AnyElement>,
    cx: &App,
) -> Stateful<gpui::Div> {
    let colors = cx.theme().colors.clone();
    let hover = colors.accent;
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .flex()
        .items_center()
        .gap(px(8.0))
        .min_h(px(28.0))
        .rounded(px(8.0))
        .px(px(8.0))
        .py(px(4.0))
        .text_size(px(12.0))
        .text_color(colors.foreground)
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .text_color(colors.muted_foreground)
                .child(icon),
        )
        .child(div().flex_1().min_w_0().truncate().child(text))
        .children(end.map(|end| {
            div()
                .flex_shrink_0()
                .text_size(px(11.0))
                .text_color(colors.muted_foreground)
                .child(end)
        }))
}

impl ConversationView {
    /// Whether the card shows this frame: a task's conversation (not an
    /// agent's own), read, with no side conversation beside it, and room.
    pub(super) fn settle_details_beside(&mut self, cx: &mut Context<Self>) {
        let side_open = self.side.read(cx).open;
        let task = self.task_id.is_some()
            && self.data().is_some_and(|data| {
                data.context.is_some()
                    && !crate::data::agent_conversation::is_agent_home(data.project_id.as_deref())
                    && !crate::data::conversations::is_conversation(data.project_id.as_deref())
            });
        self.details_wanted = task && !side_open;
        let beside = self.details_wanted && fits(self.stage_width.get());
        self.details_beside = beside;
        let composer = self.composer.clone();
        if composer.read(cx).details_beside != beside {
            composer.update(cx, |composer, cx| {
                composer.details_beside = beside;
                cx.notify();
            });
        }
    }

    /// Measures the conversation's area as it is laid out; a width that
    /// shows or hides the card draws the window again.
    pub(super) fn stage_probe(&self, cx: &Context<Self>) -> impl IntoElement {
        let width = self.stage_width.clone();
        let view = cx.entity_id();
        let (wanted, beside) = (self.details_wanted, self.details_beside);
        gpui::canvas(
            move |bounds, _, cx| {
                let measured = f32::from(bounds.size.width);
                width.set(measured);
                // Mid-draw a window refresh is dropped; the view's own
                // notice draws it again once this frame is done.
                if (wanted && fits(measured)) != beside {
                    cx.notify(view);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    pub(super) fn details_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let environment = self.environment_section(cx);
        let has_environment = environment.is_some();
        let agents = self.agents_section(has_environment, cx);
        div()
            .flex_shrink_0()
            .w(px(CARD_SPACE))
            .pt(px(12.0))
            .pr(px(12.0))
            .child(
                div()
                    .id("details-card")
                    .debug_selector(|| "details-card".into())
                    .w(px(CARD_WIDTH))
                    .max_h_full()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .rounded(px(14.0))
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.card)
                    .shadow(vec![gpui::BoxShadow {
                        color: gpui::black().opacity(0.08),
                        offset: gpui::point(px(0.0), px(8.0)),
                        blur_radius: px(28.0),
                        spread_radius: px(0.0),
                        inset: false,
                    }])
                    .child(self.delivery_card.clone())
                    .children(environment)
                    .children(agents),
            )
            .into_any_element()
    }

    /// "Ambiente": the project with its port (opened in the Browser) and
    /// the preferred editor.
    fn environment_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let data = self.data()?;
        let context = data.context.clone()?;
        // A task of another machine: its place, its ports through the
        // tunnel, and no editor of this computer.
        let place = data
            .workspace_path
            .as_deref()
            .and_then(crate::data::machine_places::of_path)
            .map(|(_, place)| place);
        let tunneled = place.is_some();
        let project = context
            .project_label
            .clone()
            .map(SharedString::from)
            .unwrap_or_else(|| cx.t("composer.executionDock.projectFallback"));
        let port = context.port.map(|port| {
            let url = format!("http://localhost:{port}");
            div()
                .id("details-port")
                .debug_selector(|| "details-port".into())
                .rounded(px(6.0))
                .px(px(4.0))
                .cursor_pointer()
                .hover(|style| style.text_decoration_1())
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(ConversationEvent::OpenBrowserAt(url.clone()))
                }))
                .child(if tunneled {
                    cx.t_with(
                        "machinePlace.tunnelPort",
                        &Args::default().with("port", port.to_string()),
                    )
                } else {
                    cx.t_with(
                        "composer.executionDock.taskPort",
                        &Args::default().with("port", port.to_string()),
                    )
                })
                .into_any_element()
        });
        let machine_row = place.map(|place| {
            let colors = cx.theme().colors.clone();
            let state = cx.t(if place.connected {
                "sidebar.machineOn"
            } else if place.connecting {
                "sidebar.machineConnectingLower"
            } else {
                "sidebar.machineOff"
            });
            // As on Máquinas: a full dot answering, a hollow one not, the
            // spinner while it is tried again (`maquina-fora-do-ar.html`).
            let dot = if place.connecting {
                crate::ui::spinner("details-machine-connecting", 10.0).into_any_element()
            } else {
                div()
                    .size(px(6.0))
                    .rounded_full()
                    .when(place.connected, |dot| dot.bg(colors.success))
                    .when(!place.connected, |dot| {
                        dot.border(px(1.5)).border_color(colors.muted_foreground)
                    })
                    .into_any_element()
            };
            row(
                "details-machine",
                crate::ui::Icon::new(if place.connected {
                    "server"
                } else {
                    "server-off"
                })
                .size(14.0)
                .into_any_element(),
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .child(SharedString::from(place.name.clone()))
                    .into_any_element(),
                Some(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .text_color(colors.muted_foreground)
                        .child(dot)
                        .child(state)
                        .into_any_element(),
                ),
                cx,
            )
            .cursor_default()
        });
        let glyph = ProjectGlyph::new(
            context.project_icon.as_deref(),
            context.project_color.as_deref(),
            context.project_seed.as_deref(),
        )
        .size(GlyphSize::Tiny)
        .into_any_element();
        let project_row = row(
            "details-project",
            glyph,
            div().child(project).into_any_element(),
            port,
            cx,
        )
        .cursor_default();
        let editor = dcc_infra::editor_launch::editor(self.header.editor)
            .unwrap_or(&dcc_infra::editor_launch::EDITORS[0]);
        let (id, available) = (editor.id, data.workspace_path.is_some());
        let editor_row = row(
            "details-editor",
            EditorIcon::new(id).size(14.0).into_any_element(),
            div()
                .child(cx.t_with(
                    "taskDetails.openIn",
                    &Args::default().with("editor", editor.label),
                ))
                .into_any_element(),
            None,
            cx,
        )
        .when(!available, |row| row.opacity(0.5).cursor_default())
        .when(available, |row| {
            row.on_click(
                cx.listener(move |_, _, _, cx| cx.emit(ConversationEvent::OpenInEditor(id))),
            )
        });
        Some(
            div()
                .debug_selector(|| "details-environment".into())
                .flex()
                .flex_col()
                .px(px(6.0))
                .py(px(8.0))
                .child(
                    div()
                        .px(px(8.0))
                        .pb(px(4.0))
                        .child(section_label(cx.t("taskDetails.environment"), cx)),
                )
                .children(machine_row)
                .child(project_row)
                .children(always_on::rows(&context.always_on, cx))
                .when(!tunneled, |section| section.child(editor_row))
                .into_any_element(),
        )
    }

    /// "Agentes": who asked for this conversation and the delegations it
    /// started, newest first; a click opens one. None without any.
    fn agents_section(&self, divided: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let data = self.data()?;
        let session = data.session_id.as_deref();
        let kids: Vec<_> = children(&data.delegations, session)
            .into_iter()
            .cloned()
            .collect();
        let from = parent(&data.delegations, session).cloned();
        if kids.is_empty() && from.is_none() {
            return None;
        }
        let colors = cx.theme().colors.clone();
        let sessions = data.sessions.clone();
        let running = kids.iter().filter(|record| is_active(record)).count();
        let heading = if running > 0 {
            cx.t_with("taskDetails.agentsRunning", &Args::count(running as i64))
        } else {
            cx.t("taskDetails.agents")
        };
        let parent_row = from.map(|record| {
            let parent_id = record.parent_session_id.clone();
            let name = session_title(&sessions, Some(&parent_id))
                .map(|title| SharedString::from(title.to_string()))
                .unwrap_or_else(|| cx.t("delegation.lineage.parentSession"));
            row(
                "details-parent",
                crate::ui::Icon::new("corner-left-up")
                    .size(14.0)
                    .into_any_element(),
                div().child(name).into_any_element(),
                Some(
                    div()
                        .child(cx.t("delegation.lineage.delegatedBy"))
                        .into_any_element(),
                ),
                cx,
            )
            .on_click(cx.listener(move |view, _, _, cx| view.select_session(parent_id.clone(), cx)))
            .into_any_element()
        });
        let mut rows = Vec::new();
        for (index, record) in kids.iter().take(MAX_AGENTS).enumerate() {
            let dot = div().size(px(6.0)).rounded_full().bg(
                crate::screens::conversation::header::status_dot(
                    &record.status,
                    colors.muted_foreground,
                    colors.destructive,
                ),
            );
            let icon = div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(dot)
                .child(ProviderIcon::new(&record.provider_id).size(14.0))
                .into_any_element();
            let status = crate::screens::conversation::header::status_word(&record.status, cx);
            let child = record.child_session_id.clone();
            let line = div()
                .id(("details-agent", index))
                .debug_selector(move || format!("details-agent-{index}"))
                .child(row(
                    "details-agent-row",
                    icon,
                    div().child(title(record, &sessions)).into_any_element(),
                    Some(div().child(status).into_any_element()),
                    cx,
                ))
                .when(child.is_none(), |line| line.opacity(0.5))
                .when_some(child, |line, child| {
                    line.on_click(
                        cx.listener(move |view, _, _, cx| view.select_session(child.clone(), cx)),
                    )
                });
            rows.push(line.into_any_element());
        }
        Some(
            div()
                .debug_selector(|| "details-agents".into())
                .flex()
                .flex_col()
                .px(px(6.0))
                .py(px(8.0))
                .when(divided, |section| {
                    section.border_t_1().border_color(colors.border)
                })
                .child(
                    div()
                        .px(px(8.0))
                        .pb(px(4.0))
                        .child(section_label(heading, cx)),
                )
                .children(parent_row)
                .children(rows)
                .into_any_element(),
        )
    }
}
