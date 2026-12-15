//! A team that has only DCC's own agents: "Diga oi para a sua equipe" once
//! (Synara's "Say hi to your mates": the mascots hop in a ring around the
//! Coordinator), and the team column shows the feature — sleeping mascots
//! and "+ Novo agente" — instead of a gray sentence. Someone who already
//! made an agent never sees the sheet (`team-arrival.json`).

use std::f32::consts::PI;
use std::time::Duration;

use dcc_core::domain::agent::{AgentAvatar, REVIEWER_PRESET};
use dcc_core::domain::agent_guide::GUIDE_PRESET;
use dcc_core::domain::agent_templates::{CODE_TEAM, template_draft};
use gpui::{AnyElement, Context, FontWeight, SharedString, Window, div, prelude::*, px, relative};

use super::AgentPage;
use crate::agent::{AgentAvatarView, Mood, MoodAvatarView};
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, animated, looping};

/// The ring's faces, after the Coordinator in the middle.
const RING: &[&str] = &["frontend", "backend", "qa", "reviewer", "docs", "mobile"];

impl AgentPage {
    /// The person made an agent of their own.
    fn has_own_agents(&self, cx: &gpui::App) -> bool {
        self.sidebar
            .read(cx)
            .agents()
            .iter()
            .any(|agent| agent.preset.as_deref().is_none_or(str::is_empty))
    }

    /// The empty team's card, in place of the "Novo agente" row.
    pub(super) fn empty_team_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.sidebar.read(cx).agents().is_empty() || self.has_own_agents(cx) {
            return None;
        }
        let colors = cx.theme().colors.clone();
        let faces = CODE_TEAM.iter().filter_map(|id| {
            let draft = template_draft(id, id)?;
            Some(MoodAvatarView::new(
                SharedString::from(format!("team-empty-face-{id}")),
                &draft.avatar,
                Mood::Asleep,
                32.0,
            ))
        });
        Some(
            div()
                .debug_selector(|| "team-empty".into())
                .mx(px(4.0))
                .mt(px(14.0))
                .p(px(14.0))
                .flex()
                .flex_col()
                .items_center()
                .rounded(px(12.0))
                .border_1()
                .border_dashed()
                .border_color(colors.border)
                .child(div().flex().gap(px(2.0)).mb(px(8.0)).children(faces))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.foreground)
                        .child(cx.t("agents.hello.emptyTitle")),
                )
                .child(
                    div()
                        .mt(px(2.0))
                        .mb(px(10.0))
                        .text_center()
                        .text_size(px(11.5))
                        .text_color(colors.muted_foreground)
                        .child(cx.t("agents.hello.emptyHint")),
                )
                .child(
                    Button::new("team-new-agent")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .on_click(
                            cx.listener(|page, _, window, cx| page.open_new_agent(window, cx)),
                        )
                        .child(cx.t("agents.hello.newAgent")),
                )
                .into_any_element(),
        )
    }

    fn close_hello(&mut self, cx: &mut Context<Self>) {
        self.arrival.mark_hello();
        cx.notify();
    }

    /// "Diga oi para a sua equipe", over the page, once.
    pub(super) fn hello_sheet(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.arrival.hello_seen || self.editor.is_some() {
            return None;
        }
        let agents = self.sidebar.read(cx).agents().to_vec();
        let coordinator = agents
            .iter()
            .find(|agent| agent.preset.as_deref() == Some(GUIDE_PRESET))?;
        if self.has_own_agents(cx) {
            // A team already: it never opens for them.
            self.arrival.mark_hello();
            return None;
        }
        let colors = cx.theme().colors.clone();
        let reviewer = agents
            .iter()
            .find(|agent| agent.preset.as_deref() == Some(REVIEWER_PRESET))
            .map(|agent| agent.avatar.clone());
        let ring: Vec<AgentAvatar> = RING
            .iter()
            .filter_map(|id| match *id {
                "reviewer" => reviewer.clone(),
                id => template_draft(id, id).map(|draft| draft.avatar),
            })
            .collect();
        let count = ring.len() as f32;
        let mut stage = div()
            .debug_selector(|| "agents-hello-ring".into())
            .relative()
            .w_full()
            .h(px(250.0))
            .bg(colors.muted.opacity(0.5));
        stage = stage.child(
            div()
                .absolute()
                .left(relative(0.5))
                .top(relative(0.52))
                .ml(px(-46.0))
                .mt(px(-46.0))
                .child(AgentAvatarView::new(
                    "agents-hello-center",
                    &coordinator.avatar,
                    None,
                    92.0,
                )),
        );
        for (index, avatar) in ring.iter().enumerate() {
            let angle = index as f32 / count * 2.0 * PI - PI / 2.0;
            let (x, y) = (0.5 + angle.cos() * 0.34, 0.52 + angle.sin() * 0.36);
            let phase = index as f32 / count;
            let face = div()
                .absolute()
                .left(relative(x))
                .top(relative(y))
                .ml(px(-24.0))
                .mt(px(-24.0))
                .child(AgentAvatarView::new(
                    SharedString::from(format!("agents-hello-face-{index}")),
                    avatar,
                    None,
                    48.0,
                ));
            // Each hops in turn, the next a little later.
            stage = stage.child(animated(
                face,
                SharedString::from(format!("agents-hello-hop-{index}")),
                looping(Duration::from_millis(1400)),
                cx,
                move |face, delta| {
                    let t = (delta + phase).fract();
                    let hop = if t < 0.3 {
                        (t / 0.3 * PI).sin() * 10.0
                    } else {
                        0.0
                    };
                    face.mt(px(-24.0 - hop))
                },
            ));
        }
        Some(
            div()
                .debug_selector(|| "agents-hello".into())
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .bg(gpui::black().opacity(0.3))
                .child(
                    div()
                        .mt(px(56.0))
                        .w(px(480.0))
                        .h_auto()
                        .rounded(px(14.0))
                        .overflow_hidden()
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.card)
                        .shadow_lg()
                        .child(stage)
                        .child(
                            div()
                                .p(px(20.0))
                                .flex()
                                .flex_col()
                                .items_center()
                                .child(
                                    div()
                                        .text_size(px(18.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(colors.foreground)
                                        .child(cx.t("agents.hello.title")),
                                )
                                .child(
                                    div()
                                        .mt(px(6.0))
                                        .mb(px(16.0))
                                        .mx(px(30.0))
                                        .text_center()
                                        .text_size(px(13.0))
                                        .line_height(px(20.0))
                                        .text_color(colors.muted_foreground)
                                        .child(cx.t("agents.hello.body")),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(8.0))
                                        .child(
                                            Button::new("agents-hello-later")
                                                .variant(ButtonVariant::Ghost)
                                                .size(ButtonSize::Default)
                                                .on_click(cx.listener(|page, _, _, cx| {
                                                    page.close_hello(cx)
                                                }))
                                                .child(cx.t("agents.hello.later")),
                                        )
                                        .child(
                                            Button::new("agents-hello-first")
                                                .size(ButtonSize::Default)
                                                .on_click(cx.listener(|page, _, window, cx| {
                                                    page.close_hello(cx);
                                                    page.open_new_agent(window, cx);
                                                }))
                                                .child(cx.t("agents.hello.first")),
                                        ),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
pub(super) mod tests {
    use gpui::{
        AppContext, Entity, Modifiers, TestAppContext, VisualTestContext, WindowAppearance,
    };

    use super::super::AgentPage;
    use super::super::room_tests::agent;
    use crate::data::agents::AgentRecord;
    use crate::data::loader::SidebarData;
    use crate::screens::composer::Composer;
    use crate::screens::sidebar::Sidebar;
    use crate::theme::{Theme, ThemePreference};

    pub(in super::super) fn page_with(
        agents: Vec<AgentRecord>,
        cx: &mut TestAppContext,
    ) -> (Entity<AgentPage>, &mut VisualTestContext) {
        cx.update(|cx| {
            cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
            crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
            crate::ui::text_input::bind_keys(cx);
        });
        let dir = tempfile::tempdir().unwrap();
        let seen = dir.path().join("seen.json");
        let (page, cx) = cx.add_window_view(move |window, cx| {
            let sidebar = cx.new(|cx| Sidebar::new(false, false, false, seen, cx));
            let composer = cx.new(|cx| Composer::new(window, cx));
            AgentPage::new("guide".into(), sidebar, composer, cx)
        });
        cx.simulate_resize(gpui::size(gpui::px(1200.0), gpui::px(900.0)));
        page.update(cx, |page, cx| {
            page.arrival.hello_seen = false;
            page.sidebar.update(cx, |sidebar, cx| {
                sidebar.apply_for_tests(
                    SidebarData {
                        agents,
                        ..SidebarData::default()
                    },
                    cx,
                )
            });
            page.open_room(None, cx);
        });
        cx.run_until_parked();
        (page, cx)
    }

    fn built_in() -> Vec<AgentRecord> {
        vec![
            agent(
                "guide",
                "Coordenador",
                dcc_core::domain::agent_guide::GUIDE_PRESET,
                Vec::new(),
            ),
            agent("rev", "Revisor", "reviewer", Vec::new()),
        ]
    }

    #[gpui::test]
    fn a_team_of_dccs_own_says_hi_once_and_shows_the_empty_card(cx: &mut TestAppContext) {
        let (page, cx) = page_with(built_in(), cx);
        assert!(cx.debug_bounds("agents-hello").is_some());
        assert!(cx.debug_bounds("agents-hello-ring").is_some());
        assert!(cx.debug_bounds("team-empty").is_some());
        let later = cx.debug_bounds("agents-hello-later").unwrap();
        cx.simulate_click(later.center(), Modifiers::none());
        cx.run_until_parked();
        assert!(cx.debug_bounds("agents-hello").is_none());
        assert!(page.read_with(cx, |page, _| page.arrival.hello_seen));
        // The card's button is "Novo agente".
        let new = cx.debug_bounds("team-new-agent").unwrap();
        cx.simulate_click(new.center(), Modifiers::none());
        cx.run_until_parked();
        assert!(cx.debug_bounds("agent-editor-templates-button").is_some());
    }

    #[gpui::test]
    fn the_first_teammate_opens_new_agent(cx: &mut TestAppContext) {
        let (page, cx) = page_with(built_in(), cx);
        let first = cx.debug_bounds("agents-hello-first").unwrap();
        cx.simulate_click(first.center(), Modifiers::none());
        cx.run_until_parked();
        assert!(cx.debug_bounds("agents-hello").is_none());
        assert!(page.read_with(cx, |page, _| page.editor.is_some()));
    }

    #[gpui::test]
    fn a_team_with_its_own_agents_never_sees_it(cx: &mut TestAppContext) {
        let mut team = built_in();
        let mut own = agent("a-1", "Frontend", "", Vec::new());
        own.preset = None;
        team.push(own);
        let (page, cx) = page_with(team, cx);
        assert!(cx.debug_bounds("agents-hello").is_none());
        assert!(cx.debug_bounds("team-empty").is_none());
        assert!(cx.debug_bounds("team-new-agent").is_some());
        assert!(page.read_with(cx, |page, _| page.arrival.hello_seen));
    }
}
