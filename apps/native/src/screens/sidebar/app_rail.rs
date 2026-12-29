//! The rail (`docs/mockups/trilho-lateral.html`, local): the app's areas as
//! icons down the left edge, each with the count of what waits there (amber
//! needs the person, blue is running), the tools at its foot. Tasks is the
//! home; clicking it again folds the panel beside it. "Nova tarefa" lives in
//! the panel, never here (Synara's rule: an action, not a place).

use dcc_core::domain::agent::AgentAvatar;
use dcc_core::domain::agent_guide::GUIDE_PRESET;
use gpui::{AnyElement, ClickEvent, Context, Hsla, SharedString, div, img, prelude::*, px};

use super::footer::{tool_button, update_button};
use super::navigation::{NavPage, current_shadow, surface_edge};
use super::{Sidebar, SidebarEvent};
use crate::agent::AgentAvatarView;
use crate::i18n::Translate;
use crate::screens::settings::SectionId;
use crate::theme::ActiveTheme;
use crate::theme::tailwind as tw;
use crate::ui::tooltip::Side;
use crate::ui::{ButtonSize, Icon, Tooltip, command_key, shortcut_keys, tabular_nums};

/// The rail's width, folded or not.
pub const RAIL_WIDTH: f32 = 52.0;

/// A place on the rail, in its order (⌘1…⌘8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    Tasks,
    PullRequests,
    Agents,
    Notes,
    Machines,
    Providers,
    Connectors,
    Skills,
}

impl Area {
    pub const ALL: [Area; 8] = [
        Area::Tasks,
        Area::PullRequests,
        Area::Agents,
        Area::Notes,
        Area::Machines,
        Area::Providers,
        Area::Connectors,
        Area::Skills,
    ];

    fn id(self) -> &'static str {
        match self {
            Area::Tasks => "rail-tasks",
            Area::PullRequests => "rail-pull-requests",
            Area::Agents => "rail-agents",
            Area::Notes => "rail-notes",
            Area::Machines => "rail-machines",
            Area::Providers => "rail-providers",
            Area::Connectors => "rail-connectors",
            Area::Skills => "rail-skills",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Area::Tasks => "list-todo",
            Area::PullRequests => "git-pull-request",
            Area::Agents => "users-round",
            Area::Notes => "sticky-note",
            Area::Machines => "server",
            Area::Providers => "sparkles",
            Area::Connectors => "plug",
            Area::Skills => "wand-sparkles",
        }
    }

    fn label(self, cx: &Context<Sidebar>) -> SharedString {
        match self {
            Area::Tasks => cx.t("sidebar.rail.tasks"),
            Area::PullRequests => cx.t("sidebar.pullRequests"),
            Area::Agents => cx.t("sidebar.agents"),
            Area::Notes => cx.t("notes.headingShort"),
            Area::Machines => cx.t("sidebar.rail.machines"),
            Area::Providers => cx.t("settings.sections.model.label"),
            Area::Connectors => cx.t("settings.sections.integrations.label"),
            Area::Skills => "Skills".into(),
        }
    }

    /// Its digit with ⌘.
    fn digit(self) -> String {
        let index = Area::ALL.iter().position(|area| *area == self).unwrap_or(0);
        (index + 1).to_string()
    }
}

/// What a count on an icon means: its color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tone {
    NeedsYou,
    Running,
    Found,
}

impl Sidebar {
    /// The area on screen, for the tile under its icon.
    fn current_area(&self) -> Option<Area> {
        match self.current_page {
            Some(NavPage::PullRequests) => Some(Area::PullRequests),
            Some(NavPage::Agents) => Some(Area::Agents),
            Some(NavPage::Notes) => Some(Area::Notes),
            Some(NavPage::Skills) => Some(Area::Skills),
            Some(NavPage::Place(SectionId::Connections)) => Some(Area::Machines),
            Some(NavPage::Place(SectionId::Model)) => Some(Area::Providers),
            Some(NavPage::Place(SectionId::Integrations)) => Some(Area::Connectors),
            Some(NavPage::Place(_)) => None,
            Some(NavPage::NewTask) | None => Some(Area::Tasks),
        }
    }

    /// An area picked on the rail or with its ⌘ digit.
    pub fn go(&mut self, area: Area, cx: &mut Context<Self>) {
        let event = match area {
            Area::Tasks if self.collapsed => SidebarEvent::ToggleCollapsed,
            // Tasks again, while on them: the panel folds away.
            Area::Tasks if self.current_area() == Some(Area::Tasks) => {
                SidebarEvent::ToggleCollapsed
            }
            Area::Tasks => SidebarEvent::ShowTasks,
            Area::PullRequests => SidebarEvent::OpenPullRequests,
            Area::Agents => SidebarEvent::OpenAgents,
            Area::Notes => SidebarEvent::OpenNotes,
            Area::Machines => SidebarEvent::OpenPlace(SectionId::Connections),
            Area::Providers => SidebarEvent::OpenPlace(SectionId::Model),
            Area::Connectors => SidebarEvent::OpenPlace(SectionId::Integrations),
            Area::Skills => SidebarEvent::OpenSkills,
        };
        cx.emit(event);
    }

    /// The count on an area's icon, and its color.
    pub(super) fn area_count(&self, area: Area, cx: &gpui::App) -> Option<(usize, Tone)> {
        let (count, tone) = match area {
            Area::Tasks => (self.state.attention().len(), Tone::NeedsYou),
            Area::PullRequests => (self.pr_news, Tone::NeedsYou),
            Area::Agents => {
                let (count, urgent) = self.agents_waiting(cx);
                (
                    count,
                    if urgent {
                        Tone::NeedsYou
                    } else {
                        Tone::Running
                    },
                )
            }
            Area::Skills => (self.skill_count, Tone::Found),
            _ => (0, Tone::Found),
        };
        (count > 0).then_some((count, tone))
    }

    /// The Coordinator's face, as the person dressed it; its first look
    /// before there is one.
    fn coordinator_avatar(&self) -> AgentAvatar {
        self.state
            .data
            .agents
            .iter()
            .find(|agent| agent.preset.as_deref() == Some(GUIDE_PRESET))
            .map(|agent| agent.avatar.clone())
            .unwrap_or_else(|| dcc_core::domain::agent_guide::guide_draft().avatar)
    }
}

fn count_badge(id: &'static str, count: usize, tone: Tone, cx: &Context<Sidebar>) -> AnyElement {
    let theme = cx.theme();
    let dark = theme.appearance == crate::theme::Appearance::Dark;
    let fill: Hsla = match tone {
        Tone::NeedsYou if dark => tw::AMBER_400.hsla(),
        Tone::NeedsYou => tw::AMBER_600.hsla(),
        Tone::Running if dark => tw::BLUE_400.hsla(),
        Tone::Running => tw::BLUE_500.hsla(),
        Tone::Found => tw::EMERALD_500.hsla(),
    };
    let text = if count > 9 {
        "9+".to_string()
    } else {
        count.to_string()
    };
    div()
        .debug_selector(move || format!("{id}-count"))
        .absolute()
        .top(px(-3.0))
        .right(px(-4.0))
        .flex()
        .items_center()
        .justify_center()
        .h(px(16.0))
        .min_w(px(16.0))
        .px(px(4.0))
        .rounded_full()
        .border_2()
        .border_color(theme.colors.sidebar)
        .bg(fill)
        .text_color(gpui::white())
        .text_size(px(9.5))
        .line_height(px(10.0))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .font_features(tabular_nums())
        .child(text)
        .into_any_element()
}

fn area_button(sidebar: &Sidebar, area: Area, cx: &mut Context<Sidebar>) -> AnyElement {
    let current = sidebar.current_area() == Some(area) && !sidebar.collapsed
        || sidebar.collapsed && area == Area::Tasks && sidebar.current_area() == Some(Area::Tasks);
    let count = sidebar.area_count(area, cx);
    let label = area.label(cx);
    let digit = area.digit();
    let theme = cx.theme();
    let colors = &theme.colors;
    let (muted, fg, hover) = (
        colors.muted_foreground,
        colors.foreground,
        colors.accent.opacity(0.6),
    );
    let face = if area == Area::Agents {
        AgentAvatarView::new(
            "rail-agents-face",
            &sidebar.coordinator_avatar(),
            None,
            24.0,
        )
        .still()
        .into_any_element()
    } else {
        Icon::new(area.icon())
            .size(17.0)
            .stroke(1.85)
            .color(if current { fg } else { muted })
            .into_any_element()
    };
    let id = area.id();
    let tile = div()
        .id(id)
        .relative()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(36.0))
        .rounded(px(10.0))
        .cursor_pointer()
        .when(current, |tile| {
            tile.bg(colors.popover)
                .shadow(current_shadow(surface_edge(theme)))
        })
        .when(!current, |tile| tile.hover(move |style| style.bg(hover)))
        .on_click(cx.listener(move |sidebar, _: &ClickEvent, _, cx| sidebar.go(area, cx)))
        .child(face)
        .children(count.map(|(count, tone)| count_badge(id, count, tone, cx)));
    Tooltip::new(format!("tip-{id}"), tile, move |_, cx| {
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(label.clone())
            .child(shortcut_keys(&[command_key(), digit.as_str()], cx))
            .into_any_element()
    })
    .side(Side::Right)
    .into_any_element()
}

fn separator(cx: &Context<Sidebar>) -> AnyElement {
    div()
        .flex_shrink_0()
        .w(px(22.0))
        .h(px(1.0))
        .my(px(6.0))
        .bg(surface_edge(cx.theme()))
        .into_any_element()
}

pub fn render(sidebar: &Sidebar, cx: &mut Context<Sidebar>) -> impl IntoElement {
    let mut places = Vec::new();
    for area in [Area::Tasks, Area::PullRequests, Area::Agents, Area::Notes] {
        places.push(area_button(sidebar, area, cx));
    }
    places.push(separator(cx));
    for area in [
        Area::Machines,
        Area::Providers,
        Area::Connectors,
        Area::Skills,
    ] {
        places.push(area_button(sidebar, area, cx));
    }
    // The plans' rings stand for Uso once a provider has said its plan.
    let rings = super::usage_rings::render(sidebar, cx);
    let mut foot = Vec::new();
    let usage_tool = rings
        .is_none()
        .then_some(("tool-usage", "chart-column", SidebarEvent::OpenUsage));
    for (id, icon, event) in usage_tool.into_iter().chain([
        (
            "tool-feedback",
            "message-square-more",
            SidebarEvent::OpenFeedback,
        ),
        ("tool-help", "circle-question-mark", SidebarEvent::OpenHelp),
        ("tool-settings", "settings-2", SidebarEvent::OpenSettings),
    ]) {
        foot.push(tool_button(
            id,
            icon,
            event,
            ButtonSize::Icon,
            Side::Right,
            sidebar,
            cx,
        ));
    }
    foot.extend(update_button(32.0, Side::Right, cx));
    div()
        .id("app-rail")
        .flex()
        .flex_col()
        .flex_shrink_0()
        .items_center()
        .w(px(RAIL_WIDTH))
        .h_full()
        .pt(px(10.0))
        .pb(px(12.0))
        .gap(px(6.0))
        .border_r_1()
        .border_color(surface_edge(cx.theme()))
        .child(
            div()
                .mb(px(8.0))
                .child(img(crate::assets::dcc_glyph()).size(px(20.0))),
        )
        .children(places)
        .child(div().flex_1())
        .children(super::memory_watch::render(sidebar, cx))
        .children(rings)
        .children(foot)
}
