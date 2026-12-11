//! An agent's "Perfil" (it replaces "Configuração"): a big face, its line
//! "agora", one main button that follows the moment ("Ver o que precisa"
//! or "Abrir conversa"), what it runs on, "Como está indo" (14 days: alone,
//! delivered, needed you), the month's cost by project and its recent
//! work. Triggers, routines, memory and what it may use are in "Editar".

use chrono::Local;
use dcc_core::domain::agent_budget::{AgentSpend, month_start};
use dcc_core::domain::agent_profile::{PROFILE_DAYS, ProfileDay, profile_days, profile_since};
use gpui::{AnyElement, Context, FontWeight, Hsla, SharedString, Window, div, prelude::*, px};

use super::page_tabs::AgentTab;
use super::team_state::{TeamFacts, Tone, state_line};
use super::{AgentPage, AgentPageEvent, runs_on};
use crate::data::agents::AgentState;
use crate::i18n::{Args, I18n, Locale, Translate};
use crate::screens::sidebar::AgentPageData;
use crate::theme::ActiveTheme;
use crate::theme::tailwind as tw;
use crate::ui::{Button, ButtonSize, ButtonVariant};

/// The bars' tallest, in px.
const BAR_HEIGHT: f32 = 64.0;

/// What the profile read for the shown agent.
#[derive(Clone, Debug, Default)]
pub(crate) struct ProfileRead {
    pub(crate) agent_id: Option<String>,
    pub(crate) days: Option<Vec<ProfileDay>>,
    /// The month's spend by project id, the most first.
    pub(crate) by_project: Vec<(String, AgentSpend)>,
}

type Read = (Vec<ProfileDay>, Vec<(String, AgentSpend)>);

fn read_profile(agent_id: &str) -> Option<Read> {
    let db = crate::data::loader::database_path();
    let repo = dcc_infra::db::SqliteSessionRepo::open_read_only(&db).ok()?;
    let today = Local::now().date_naive();
    let (turns, asked) = repo
        .agent_profile_turns(agent_id, &profile_since(today, PROFILE_DAYS))
        .ok()?;
    let by_project = repo
        .agent_spend_by_project(agent_id, &month_start(Local::now()))
        .ok()?;
    Some((
        profile_days(&turns, &asked, today, PROFILE_DAYS),
        by_project,
    ))
}

/// The run color of the mockup (`--run`).
fn run_color(cx: &gpui::App) -> Hsla {
    cx.theme().colors.info
}

/// A small pill: "Claude · Sonnet 5.5".
fn chip(text: SharedString, cx: &gpui::App) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .flex_none()
        .px(px(10.0))
        .py(px(3.0))
        .rounded_full()
        .border_1()
        .border_color(colors.border)
        .text_size(px(11.5))
        .text_color(colors.muted_foreground)
        .child(text)
        .into_any_element()
}

/// A profile card: a head with its title (and a note on the right) over
/// its body ("Custo do mês" too, in `spend`).
pub(super) fn profile_card(
    selector: &'static str,
    title: SharedString,
    note: Option<SharedString>,
    body: impl IntoElement,
    cx: &gpui::App,
) -> gpui::Div {
    let colors = &cx.theme().colors;
    div()
        .debug_selector(move || selector.into())
        .flex()
        .flex_col()
        .rounded(px(14.0))
        .border_1()
        .border_color(colors.border)
        .bg(colors.card)
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .px(px(14.0))
                .py(px(10.0))
                .border_b_1()
                .border_color(colors.border.opacity(0.7))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .child(title),
                )
                .children(note.map(|note| {
                    div()
                        .text_size(px(11.5))
                        .text_color(colors.muted_foreground)
                        .child(note)
                })),
        )
        .child(div().px(px(14.0)).py(px(12.0)).child(body))
}

impl AgentPage {
    fn ensure_profile(&mut self, cx: &mut Context<Self>) {
        if cfg!(test) || self.profile.agent_id.as_deref() == Some(self.agent_id.as_str()) {
            return;
        }
        let agent_id = self.agent_id.clone();
        self.profile = ProfileRead {
            agent_id: Some(agent_id.clone()),
            ..ProfileRead::default()
        };
        cx.spawn(async move |page, cx| {
            let read = cx
                .background_executor()
                .spawn({
                    let agent_id = agent_id.clone();
                    async move { read_profile(&agent_id) }
                })
                .await;
            let _ = page.update(cx, |page, cx| {
                if page.profile.agent_id.as_deref() == Some(agent_id.as_str()) {
                    if let Some((days, by_project)) = read {
                        page.profile.days = Some(days);
                        page.profile.by_project = by_project;
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The agent's "Perfil".
    pub(super) fn profile_body(
        &mut self,
        data: &AgentPageData,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ensure_profile(cx);
        let colors = cx.theme().colors.clone();
        let head = self.profile_head(data, cx);
        let chips = self.profile_chips(data, cx);
        let going = self.how_it_goes(cx);
        let cost = self.spend_card(&data.project_labels, data.agent.monthly_token_limit, cx);
        let recent = self.recent_work(data, cx);
        div()
            .id("agent-page")
            .debug_selector(|| "agent-page".into())
            .size_full()
            .min_h_0()
            .overflow_y_scroll()
            .bg(colors.background)
            .child(
                div()
                    .mx_auto()
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .max_w(px(768.0))
                    .px(px(32.0))
                    .py(px(28.0))
                    .child(head)
                    .child(chips)
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(16.0))
                            .child(div().flex_1().min_w_0().child(going))
                            .children(cost.map(|cost| div().flex_none().w(px(290.0)).child(cost))),
                    )
                    .child(recent),
            )
            .into_any_element()
    }

    /// Face, name, where it works, its line "agora" and the buttons.
    fn profile_head(&self, data: &AgentPageData, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let agent = &data.agent;
        let mood = self
            .sidebar
            .read(cx)
            .mood(&agent.id, cx)
            .unwrap_or_else(|| crate::agent::Mood::of(data.state, false, false));
        let facts = TeamFacts::read(self.sidebar.read(cx));
        let (now, tone) = state_line(agent, mood, &facts, cx);
        let dot = match tone {
            Tone::Urgent => tw::AMBER_500.hsla(),
            Tone::Active => run_color(cx),
            Tone::Quiet => colors.muted_foreground.opacity(0.6),
        };
        let projects: Vec<String> = agent
            .projects
            .iter()
            .filter_map(|id| data.project_labels.get(id).cloned())
            .collect();
        let works_in = if projects.is_empty() {
            cx.t("agents.profile.everyProject")
        } else {
            cx.t_with(
                "agents.profile.worksIn",
                &Args::default().with("projects", projects.join(", ")),
            )
        };
        let needs_you = data.state == AgentState::NeedsYou;
        let main = Button::new("agent-profile-main")
            .variant(ButtonVariant::Default)
            .size(ButtonSize::Default)
            .on_click(cx.listener(|page, _, _, cx| page.set_tab(AgentTab::Conversation, cx)))
            .child(cx.t(if needs_you {
                "agents.profile.seeNeeds"
            } else {
                "agents.profile.openConversation"
            }));
        div()
            .flex()
            .items_center()
            .gap(px(16.0))
            .child(crate::agent::MoodAvatarView::new(
                "agent-page-avatar",
                &agent.avatar,
                mood,
                88.0,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(20.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.foreground)
                            .child(agent.name.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.5))
                            .text_color(colors.muted_foreground)
                            .child(works_in),
                    )
                    .child(
                        div()
                            .debug_selector(|| "agent-page-mood".into())
                            .mt(px(6.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(12.5))
                            .text_color(colors.foreground)
                            .child(div().flex_none().size(px(7.0)).rounded_full().bg(dot))
                            .child(div().truncate().child(now)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        Button::new("agent-page-edit")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Default)
                            .on_click(
                                cx.listener(|page, _, window, cx| page.open_editor(window, cx)),
                            )
                            .child(cx.t("agents.page.edit")),
                    )
                    .child(main),
            )
            .into_any_element()
    }

    /// What it runs on, how it starts a task and its limit.
    fn profile_chips(&self, data: &AgentPageData, cx: &mut Context<Self>) -> AnyElement {
        let agent = &data.agent;
        let mut chips = vec![chip(runs_on(agent, self.composer.read(cx), cx), cx)];
        chips.push(chip(
            cx.t(if agent.auto_start_tasks {
                "agents.profile.startsAlone"
            } else {
                "agents.profile.asksFirst"
            }),
            cx,
        ));
        if let Some(limit) = agent.monthly_token_limit {
            chips.push(chip(
                cx.t_with(
                    "agents.profile.limit",
                    &Args::default().with("limit", super::editor_budget::tokens_short(limit)),
                ),
                cx,
            ));
        }
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .children(chips)
            .into_any_element()
    }

    /// "Como está indo": one bar a day.
    fn how_it_goes(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let days = self
            .profile
            .days
            .clone()
            .unwrap_or_else(|| vec![ProfileDay::default(); PROFILE_DAYS]);
        let tallest = days.iter().map(ProfileDay::total).max().unwrap_or(0).max(1) as f32;
        let unit = (BAR_HEIGHT - 4.0) / tallest;
        let alone = colors.muted_foreground.opacity(0.35);
        let delivered = run_color(cx);
        let needed = tw::AMBER_500.hsla();
        let bars = days.iter().enumerate().map(|(index, day)| {
            let part = |count: u32, color: Hsla| {
                (count > 0).then(|| div().w_full().h(px(count as f32 * unit)).bg(color))
            };
            div()
                .debug_selector(move || format!("agent-profile-day-{index}"))
                .flex_1()
                .flex()
                .flex_col()
                .justify_end()
                .h(px(BAR_HEIGHT))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .rounded(px(3.0))
                        .overflow_hidden()
                        .children(part(day.needed_you, needed))
                        .children(part(day.delivered, delivered))
                        .children(part(day.alone, alone))
                        .when(day.total() == 0, |bar| bar.h(px(4.0)).bg(alone)),
                )
        });
        let legend = [
            (alone, "agents.profile.alone"),
            (delivered, "agents.profile.delivered"),
            (needed, "agents.profile.neededYou"),
        ]
        .into_iter()
        .map(|(color, key)| {
            div()
                .flex()
                .items_center()
                .gap(px(5.0))
                .child(div().size(px(8.0)).rounded(px(2.0)).bg(color))
                .child(cx.t(key))
        });
        // No turn in the days shown: one line says so over the flat bars.
        let quiet = days.iter().all(|day| day.total() == 0).then(|| {
            div()
                .mb(px(-24.0))
                .h(px(24.0))
                .text_size(px(12.5))
                .text_color(colors.muted_foreground)
                .child(cx.t_with("agents.profile.quiet", &Args::count(PROFILE_DAYS as i64)))
        });
        let body = div()
            .children(quiet)
            .child(div().flex().items_end().gap(px(4.0)).children(bars))
            .child(
                div()
                    .mt(px(8.0))
                    .flex()
                    .flex_wrap()
                    .gap(px(12.0))
                    .text_size(px(11.0))
                    .text_color(colors.muted_foreground)
                    .children(legend),
            );
        profile_card(
            "agent-profile-going",
            cx.t("agents.profile.going"),
            Some(cx.t_with("agents.profile.days", &Args::count(PROFILE_DAYS as i64))),
            body,
            cx,
        )
        .into_any_element()
    }

    /// "Trabalho recente": its tasks and, for the Reviewer, its pull
    /// request reviews, as one list, the newest first, a dot for where each
    /// stands. Opening one goes to it.
    fn recent_work(&self, data: &AgentPageData, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let english = cx.global::<I18n>().locale() == Locale::En;
        let now_ms = chrono::Utc::now().timestamp_millis();
        let agent = &data.agent;
        let home = dcc_core::domain::agent_conversation::home_project_id(&agent.id);
        let mut rows: Vec<(String, AnyElement)> = agent
            .sessions
            .iter()
            .zip(&data.unread)
            // Its own conversation is the "Conversa" tab.
            .filter(|(session, _)| session.project_id != home)
            .enumerate()
            .map(|(index, (session, unread))| {
                let name = data
                    .task_names
                    .get(&session.workspace_id)
                    .cloned()
                    .or_else(|| session.title.clone())
                    .unwrap_or_else(|| session.session_id.clone());
                let dot = match session.state {
                    AgentState::Working => run_color(cx),
                    AgentState::NeedsYou => tw::AMBER_500.hsla(),
                    AgentState::Done => tw::EMERALD_600.hsla(),
                    _ => colors.muted_foreground.opacity(0.6),
                };
                let when = if session.state == AgentState::Working {
                    cx.t("agents.profile.now").to_string()
                } else {
                    crate::data::pr_hub::relative_date(
                        Some(session.updated_at.as_str()),
                        now_ms,
                        english,
                    )
                };
                let (task_id, session_id) =
                    (session.workspace_id.clone(), session.session_id.clone());
                let name = div()
                    .when(*unread, |name| name.font_weight(FontWeight::MEDIUM))
                    .child(name);
                let row = recent_row(
                    SharedString::from(format!("agent-session-{index}")),
                    dot,
                    name.into_any_element(),
                    data.project_labels.get(&session.project_id).cloned(),
                    when,
                    cx,
                )
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(AgentPageEvent::OpenSession {
                        task_id: task_id.clone(),
                        session_id: session_id.clone(),
                    })
                }))
                .into_any_element();
                (session.updated_at.clone(), row)
            })
            .collect();
        rows.extend(self.pr_review_rows(data, english, now_ms, cx));
        rows.sort_by(|a, b| b.0.cmp(&a.0));
        let reviewer = agent.preset.as_deref() == Some(crate::data::agents::REVIEWER_PRESET);
        let body = if rows.is_empty() {
            div()
                .text_size(px(12.5))
                .text_color(colors.muted_foreground)
                .child(cx.t(if reviewer {
                    "agents.page.noSessions"
                } else {
                    "agents.page.agentNoSessions"
                }))
                .into_any_element()
        } else {
            div()
                .debug_selector(|| "agent-sessions".into())
                .flex()
                .flex_col()
                .children(rows.into_iter().map(|(_, row)| row))
                .into_any_element()
        };
        profile_card(
            "agent-profile-recent",
            cx.t("agents.profile.recent"),
            None,
            body,
            cx,
        )
        .into_any_element()
    }
}

/// One line of "Trabalho recente": a dot, the name, a muted detail (the
/// project, `repo#12`) and when.
pub(super) fn recent_row(
    id: SharedString,
    dot: Hsla,
    name: AnyElement,
    detail: Option<String>,
    when: String,
    cx: &gpui::App,
) -> gpui::Stateful<gpui::Div> {
    let colors = &cx.theme().colors;
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .flex()
        .items_center()
        .gap(px(8.0))
        .py(px(4.0))
        .cursor_pointer()
        .text_size(px(12.5))
        .hover(|row| row.opacity(0.8))
        .child(div().flex_none().size(px(7.0)).rounded_full().bg(dot))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(colors.foreground)
                        .child(name),
                )
                .children(detail.map(|detail| {
                    div()
                        .flex_none()
                        .text_color(colors.muted_foreground)
                        .child(detail)
                })),
        )
        .child(
            div()
                .flex_none()
                .text_size(px(11.5))
                .text_color(colors.muted_foreground)
                .child(when),
        )
}
