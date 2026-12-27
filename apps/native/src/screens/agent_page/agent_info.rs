//! The agent's panel beside its conversation (Synara's MateInfoPanel),
//! opened by the name at the top: read only — the face, the name, what it is
//! for and its skills, then "Atividade" (`agent_activity`) or "Biblioteca"
//! (`agent_library`). The gear opens the sheet that changes it
//! (`agent_sheet`); nothing changes here.

use gpui::{AnyElement, Context, FontWeight, SharedString, Window, div, prelude::*, px};

use super::AgentPage;
use super::conversation::room_session;
use crate::agent::Mood;
use crate::data::agents::{AgentRecord, AgentState, REVIEWER_PRESET};
use crate::data::machine_care::reachable;
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, ToggleGroup, Tooltip};
use dcc_core::domain::agent_guide::GUIDE_PRESET;

/// The panel's width (Synara's `mateInfo.css`).
pub(crate) const INFO_WIDTH: f32 = 340.0;

/// The panel's state on the page.
#[derive(Clone, Debug, Default)]
pub(crate) struct InfoPanel {
    pub(crate) open: bool,
    /// "Biblioteca" instead of "Atividade".
    pub(crate) library: bool,
    /// Rows shown on "Esta semana" and "Antigas" ("Mostrar mais" adds).
    pub(crate) shown: [usize; 2],
}

/// The one line under the name: DCC's agents say what they are for; the
/// person's, the first sentence of what they wrote.
fn role_line(agent: &AgentRecord, cx: &gpui::App) -> SharedString {
    match agent.preset.as_deref() {
        Some(GUIDE_PRESET) => cx.t("agents.info.roleGuide"),
        Some(REVIEWER_PRESET) => cx.t("agents.info.roleReviewer"),
        _ => {
            let first = agent.role.split(['\n', '.']).next().unwrap_or("").trim();
            SharedString::from(first.to_string())
        }
    }
}

impl AgentPage {
    /// The agent the panel is about: the Coordinator on the team's
    /// conversation, else the one shown.
    pub(super) fn info_agent(&self, cx: &gpui::App) -> Option<AgentRecord> {
        let agents = self.team(cx);
        if self.room_open {
            agents
                .iter()
                .find(|agent| agent.preset.as_deref() == Some(GUIDE_PRESET))
                .cloned()
        } else {
            agents
                .iter()
                .find(|agent| agent.id == self.agent_id)
                .cloned()
        }
    }

    /// The name at the top clicked: the panel opens or closes.
    pub(crate) fn toggle_info(&mut self, cx: &mut Context<Self>) {
        self.info.open = !self.info.open;
        self.info.shown = [0, 0];
        cx.notify();
    }

    /// An agent's conversation with its panel open ("Ver perfil").
    pub(crate) fn show_info(&mut self, agent_id: String, cx: &mut Context<Self>) {
        self.show(agent_id, cx);
        self.info.open = true;
        cx.notify();
    }

    fn info_button(
        id: &'static str,
        icon: &'static str,
        tip: SharedString,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        Tooltip::text(
            SharedString::from(format!("{id}-tip")),
            Button::new(id)
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .on_click(cx.listener(move |page, _, window, cx| on_click(page, window, cx)))
                .child(Icon::new(icon).size(14.0)),
            tip,
        )
        .into_any_element()
    }

    /// The panel, while open.
    pub(super) fn info_panel(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.info.open {
            return None;
        }
        let agent = self.info_agent(cx)?;
        let colors = cx.theme().colors.clone();
        let mood = self
            .sidebar
            .read(cx)
            .mood(&agent.id, cx)
            .unwrap_or_else(|| Mood::of(AgentState::Idle, false, false));
        let whole = room_session(&agent).is_some().then(|| {
            Self::info_button(
                "agent-info-whole",
                "message-square",
                cx.t("agents.tabs.whole"),
                |page, _, cx| {
                    if page.room_open
                        && let Some(id) = page.info_agent(cx).map(|agent| agent.id)
                    {
                        page.agent_id = id;
                    }
                    page.open_conversation(cx)
                },
                cx,
            )
        });
        let agent_id = agent.id.clone();
        let settings = reachable(self.place.as_deref(), cx).then(|| {
            Self::info_button(
                "agent-info-settings",
                "settings-2",
                cx.t("agents.info.settings"),
                move |page, window, cx| page.open_sheet(agent_id.clone(), window, cx),
                cx,
            )
        });
        let close = Self::info_button(
            "agent-info-close",
            "x",
            cx.t("agents.info.close"),
            |page, _, cx| page.toggle_info(cx),
            cx,
        );
        let skills: Vec<AnyElement> = agent
            .skills
            .iter()
            .map(|skill| {
                div()
                    .h(px(22.0))
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .rounded_full()
                    .border_1()
                    .border_color(colors.border)
                    .text_size(px(11.0))
                    .text_color(colors.muted_foreground)
                    .child(skill.clone())
                    .into_any_element()
            })
            .collect();
        let page = cx.entity().downgrade();
        let tabs = ToggleGroup::new(
            "agent-info-view",
            vec![cx.t("agents.info.activity"), cx.t("agents.info.library")],
            Some(usize::from(self.info.library)),
        )
        .on_select(move |index, _, cx| {
            let _ = page.update(cx, |page, cx| {
                page.info.library = index == 1;
                cx.notify();
            });
        });
        let view = if self.info.library {
            self.library_view(&agent, cx)
        } else {
            self.activity_view(&agent, cx)
        };
        let role = role_line(&agent, cx);
        Some(
            div()
                .debug_selector(|| "agent-info".into())
                .flex_none()
                .w(px(INFO_WIDTH))
                .h_full()
                .flex()
                .flex_col()
                .border_l_1()
                .border_color(colors.border)
                .bg(colors.background)
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(2.0))
                        .px(px(10.0))
                        .pt(px(10.0))
                        .children(whole)
                        .children(settings)
                        .child(close),
                )
                .child(
                    div()
                        .id("agent-info-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(6.0))
                                .px(px(20.0))
                                .pt(px(4.0))
                                .pb(px(14.0))
                                .child(crate::agent::MoodAvatarView::new(
                                    "agent-info-face",
                                    &agent.avatar,
                                    mood,
                                    88.0,
                                ))
                                .child(
                                    div()
                                        .debug_selector(|| "agent-info-name".into())
                                        .text_size(px(17.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(colors.foreground)
                                        .child(agent.name.clone()),
                                )
                                .when(!role.is_empty(), |head| {
                                    head.child(
                                        div()
                                            .text_center()
                                            .text_size(px(12.0))
                                            .text_color(colors.muted_foreground)
                                            .child(role),
                                    )
                                })
                                .when(!skills.is_empty(), |head| {
                                    head.child(
                                        div()
                                            .debug_selector(|| "agent-info-skills".into())
                                            .flex()
                                            .flex_wrap()
                                            .justify_center()
                                            .gap(px(4.0))
                                            .pt(px(2.0))
                                            .children(skills),
                                    )
                                }),
                        )
                        .child(div().px(px(20.0)).pb(px(12.0)).child(tabs))
                        .child(div().px(px(14.0)).pb(px(14.0)).child(view)),
                )
                .into_any_element(),
        )
    }
}

/// A card of the panel: a quiet title over its rows (Synara's info card).
pub(super) fn info_card(
    selector: &'static str,
    title: SharedString,
    rows: Vec<AnyElement>,
    more: Option<AnyElement>,
    cx: &gpui::App,
) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .debug_selector(move || selector.into())
        .flex()
        .flex_col()
        .p(px(4.0))
        .rounded(px(12.0))
        .border_1()
        .border_color(colors.foreground.opacity(0.09))
        .child(
            div()
                .px(px(8.0))
                .pt(px(6.0))
                .pb(px(4.0))
                .text_size(px(11.0))
                .text_color(colors.muted_foreground)
                .child(title),
        )
        .children(rows)
        .children(more)
        .into_any_element()
}

/// One row of a card: what stands for it (a face, an icon), its title, a
/// quiet second line and when, at the right.
pub(super) fn info_row(
    id: SharedString,
    lead: AnyElement,
    title: SharedString,
    sub: Option<(SharedString, Option<gpui::Hsla>)>,
    when: Option<String>,
    strong: bool,
    cx: &gpui::App,
) -> gpui::Stateful<gpui::Div> {
    let colors = &cx.theme().colors;
    let hover = colors.foreground.opacity(0.07);
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .flex()
        .items_center()
        .gap(px(8.0))
        .px(px(8.0))
        .py(px(6.0))
        .rounded(px(8.0))
        .cursor_pointer()
        .hover(move |row| row.bg(hover))
        .child(div().flex_none().child(lead))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.5))
                        .font_weight(if strong {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(colors.foreground)
                        .child(title),
                )
                .children(sub.map(|(text, color)| {
                    div()
                        .truncate()
                        .text_size(px(11.0))
                        .text_color(color.unwrap_or(colors.muted_foreground))
                        .child(text)
                })),
        )
        .children(when.map(|when| {
            div()
                .flex_none()
                .text_size(px(11.0))
                .text_color(colors.muted_foreground)
                .child(when)
        }))
}

/// A small square with an icon, for a row with no face.
pub(super) fn info_icon(icon: &'static str, cx: &gpui::App) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .size(px(22.0))
        .rounded(px(7.0))
        .bg(colors.foreground.opacity(0.05))
        .flex()
        .items_center()
        .justify_center()
        .child(Icon::new(icon).size(12.0).color(colors.muted_foreground))
        .into_any_element()
}
