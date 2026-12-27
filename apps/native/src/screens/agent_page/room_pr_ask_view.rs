//! The pull request cards under a task of the conversation (mockup
//! "Abrir PR e fazer merge pela conversa"): the agent's face and the
//! question, what it rests on, and "Agora não" before the button that acts.
//! Answered, a card turns into one muted line; refused, it says why in red
//! and keeps its buttons. What they do is `room_pr_ask`.

use gpui::{AnyElement, Context, FontWeight, Hsla, SharedString, div, prelude::*, px};

use super::room::{RoomEvent, TeamRoom};
use super::room_pr_ask::{Checks, Look, merge_key, ship_key};
use crate::agent::AgentAvatarView;
use crate::data::agent_place::machine_of;
use crate::data::machine_care::{triggers_of, works_alone};
use crate::data::pr_ask::{Ask, ask_of, own_request};
use crate::data::pr_ask_store::{Answer, asks};
use crate::data::task_reports::TaskReport;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant};

/// A question in words, the branch or base in code type.
fn question(text: SharedString, code: &str, colors: &crate::theme::Palette) -> AnyElement {
    let text = text.to_string();
    let mut line = div()
        .flex()
        .flex_wrap()
        .items_baseline()
        .text_size(px(13.5))
        .font_weight(FontWeight::SEMIBOLD);
    match (!code.is_empty()).then(|| text.find(code)).flatten() {
        Some(at) => {
            line = line
                .child(text[..at].to_string())
                .child(
                    div()
                        .mx(px(3.0))
                        .px(px(4.0))
                        .rounded(px(4.0))
                        .bg(colors.muted)
                        .font_family("Geist Mono")
                        .text_size(px(12.0))
                        .child(code.to_string()),
                )
                .child(text[at + code.len()..].to_string());
        }
        None => line = line.child(text),
    }
    line.into_any_element()
}

struct Card {
    id: String,
    face: Option<dcc_core::domain::agent::AgentAvatar>,
    question: AnyElement,
    pending: bool,
    facts: Vec<AnyElement>,
    /// The answered line, or why it was refused (red), and its button.
    said: Option<(SharedString, bool, Option<AnyElement>)>,
    buttons: Vec<AnyElement>,
}

impl TeamRoom {
    fn draw_card(&self, card: Card, cx: &Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let border: Hsla = if card.pending {
            colors.warning.opacity(0.55)
        } else {
            colors.border
        };
        let id = card.id.clone();
        div()
            .debug_selector(move || id.clone())
            .max_w(px(560.0))
            .rounded(px(16.0))
            .border_1()
            .border_color(border)
            .bg(colors.card)
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(9.0))
                    .px(px(14.0))
                    .pt(px(12.0))
                    .pb(px(4.0))
                    .children(card.face.map(|face| {
                        AgentAvatarView::new(
                            SharedString::from(format!("{}-face", card.id)),
                            &face,
                            None,
                            24.0,
                        )
                    }))
                    .child(card.question),
            )
            .when(!card.facts.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .pl(px(47.0))
                        .pr(px(14.0))
                        .pb(px(10.0))
                        .text_size(px(12.0))
                        .text_color(colors.muted_foreground)
                        .children(card.facts),
                )
            })
            .children(card.said.map(|(text, refused, button)| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(14.0))
                    .py(px(9.0))
                    .border_t_1()
                    .border_color(colors.border)
                    .text_size(px(12.0))
                    .text_color(if refused {
                        colors.destructive
                    } else {
                        colors.muted_foreground
                    })
                    .child(div().flex_1().min_w_0().child(text))
                    .children(button)
            }))
            .when(!card.buttons.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.0))
                        .px(px(14.0))
                        .py(px(10.0))
                        .border_t_1()
                        .border_color(colors.border)
                        .children(card.buttons),
                )
            })
            .into_any_element()
    }

    /// The task's pull request cards, under its row of the report.
    pub(super) fn ask_cards(
        &self,
        task: &TaskReport,
        task_id: &str,
        committed: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(mut ask) = self.sidebar.read(cx).task_ask(task_id, committed) else {
            return Vec::new();
        };
        let stored = asks(cx);
        let ship_answer = stored
            .and_then(|asks| asks.answer(task_id, None))
            .map(|answered| answered.answer);
        ask.facts.asked_again = ship_answer == Some(Answer::AskAgain);
        // By the agent's own computer: a machine that delivers by itself.
        let sends = machine_of(&ask.agent_id).is_none_or(|machine| works_alone(machine, cx));
        ask.facts.delivers_itself = sends
            && triggers_of(&ask.agent_id, cx).is_some_and(|(triggers, id)| {
                triggers.may_deliver(id, &ask.project_id, &ask.ended_at)
            });
        let due = ask_of(&ask.facts, chrono::Utc::now());
        let request = own_request(&ask.facts).cloned();
        let merge_answer = request
            .as_ref()
            .and_then(|pr| stored?.answer(task_id, Some(pr.number)))
            .map(|answered| answered.answer);
        let face = self
            .team(cx)
            .iter()
            .find(|agent| agent.id == ask.agent_id)
            .map(|agent| agent.avatar.clone());
        let colors = cx.theme().colors.clone();
        let mut cards = Vec::new();
        // Git's branch, else the one an answer kept (a completed task's
        // worktree is no longer read): never the base a task falls back to.
        let branch = ask
            .facts
            .git
            .as_ref()
            .map(|git| git.branch.clone())
            .filter(|branch| !branch.trim().is_empty())
            .or_else(|| stored.and_then(|asks| asks.branch(task_id)))
            .unwrap_or_default();
        let ship_args = Args::default()
            .with("branch", branch.clone())
            .with("project", ask.project_name.clone());
        let ship_question = |cx: &Context<Self>| {
            let key = if branch.is_empty() {
                "agents.prAsk.ship.titleNoBranch"
            } else {
                "agents.prAsk.ship.title"
            };
            question(cx.t_with(key, &ship_args), &branch, &colors)
        };
        // "Abrir PR?": pending, refused, or answered.
        let key = ship_key(task_id);
        match ship_answer {
            Some(Answer::Opened) => {
                let open = request.as_ref().and_then(|pr| pr.url.clone()).map(|url| {
                    Button::new(SharedString::from(format!("pr-ask-open-{task_id}")))
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Xs)
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(RoomEvent::OpenPullRequest(url.clone()))
                        }))
                        .child(cx.t("agents.prAsk.ship.openRequest"))
                        .into_any_element()
                });
                let said = match &request {
                    Some(pr) => cx.t_with(
                        "agents.prAsk.ship.opened",
                        &Args::default().with("number", pr.number.to_string()),
                    ),
                    None => cx.t("agents.prAsk.ship.sent"),
                };
                cards.push(Card {
                    id: format!("pr-ask-ship-{task_id}"),
                    face: face.clone(),
                    question: ship_question(cx),
                    pending: false,
                    facts: Vec::new(),
                    said: Some((said, false, open)),
                    buttons: Vec::new(),
                });
            }
            Some(Answer::NotNow) if request.is_none() => {
                let id = task_id.to_string();
                let again = Button::new(SharedString::from(format!("pr-ask-again-{task_id}")))
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Xs)
                    .on_click(cx.listener(move |room, _, _, cx| {
                        room.answer_pr(&id, None, Answer::AskAgain, cx)
                    }))
                    .child(cx.t("agents.prAsk.askAgain"))
                    .into_any_element();
                cards.push(Card {
                    id: format!("pr-ask-ship-{task_id}"),
                    face: face.clone(),
                    question: ship_question(cx),
                    pending: false,
                    facts: Vec::new(),
                    said: Some((cx.t("agents.prAsk.notNow"), false, Some(again))),
                    buttons: Vec::new(),
                });
            }
            _ if matches!(due, Some(Ask::Ship { .. })) => {
                let busy = self.pr_ask.busy.contains(&key);
                let refused = self.pr_ask.errors.get(&key).cloned();
                let counts = Args::count(task.files as i64)
                    .with("additions", task.additions.to_string())
                    .with("deletions", task.deletions.to_string());
                let (not_now, now) = (task_id.to_string(), task_id.to_string());
                cards.push(Card {
                    id: format!("pr-ask-ship-{task_id}"),
                    face: face.clone(),
                    question: ship_question(cx),
                    pending: true,
                    facts: vec![
                        div()
                            .child(cx.t_with("agents.prAsk.ship.files", &counts))
                            .into_any_element(),
                        div()
                            .child(cx.t("agents.prAsk.ship.nothingSent"))
                            .into_any_element(),
                    ],
                    said: refused.map(|why| {
                        (
                            cx.t_with("agents.prAsk.refused", &Args::default().with("reason", why)),
                            true,
                            None,
                        )
                    }),
                    buttons: vec![
                        Button::new(SharedString::from(format!("pr-ask-ship-not-now-{task_id}")))
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .disabled(busy)
                            .on_click(cx.listener(move |room, _, _, cx| {
                                room.answer_pr(&not_now, None, Answer::NotNow, cx)
                            }))
                            .child(cx.t("agents.prAsk.notNow"))
                            .into_any_element(),
                        Button::new(SharedString::from(format!("pr-ask-ship-now-{task_id}")))
                            .size(ButtonSize::Sm)
                            .disabled(busy)
                            .on_click(
                                cx.listener(move |room, _, _, cx| room.ship_now(now.clone(), cx)),
                            )
                            .child(if busy {
                                cx.t("agents.prAsk.ship.sending")
                            } else {
                                cx.t("agents.prAsk.ship.now")
                            })
                            .into_any_element(),
                    ],
                });
            }
            _ => {}
        }
        // "Fazer merge?": its pull request open and ready.
        if let Some(pr) = request {
            let base = pr
                .base_branch
                .clone()
                .unwrap_or_else(|| ask.facts.base_branch.clone());
            let args = Args::default()
                .with("number", pr.number.to_string())
                .with("base", base.clone());
            let title = question(cx.t_with("agents.prAsk.merge.title", &args), &base, &colors);
            match merge_answer {
                Some(answer @ (Answer::Merged | Answer::NotNow)) => {
                    let said = if answer == Answer::Merged {
                        cx.t_with("agents.prAsk.merge.merged", &args)
                    } else {
                        cx.t("agents.prAsk.merge.later")
                    };
                    cards.push(Card {
                        id: format!("pr-ask-merge-{task_id}"),
                        face,
                        question: title,
                        pending: false,
                        facts: Vec::new(),
                        said: Some((said, false, None)),
                        buttons: Vec::new(),
                    });
                }
                _ if matches!(due, Some(Ask::Merge { .. })) => {
                    let key = merge_key(task_id, pr.number);
                    if !self.pr_ask.looks.contains_key(&key) {
                        let (room, id, root, number) = (
                            cx.entity(),
                            task_id.to_string(),
                            ask.root.clone(),
                            pr.number,
                        );
                        cx.defer(move |cx| {
                            room.update(cx, |room, cx| room.look_up(&id, number, &root, cx))
                        });
                    }
                    let look = self
                        .pr_ask
                        .looks
                        .get(&key)
                        .cloned()
                        .unwrap_or(Look::Loading);
                    let busy = self.pr_ask.busy.contains(&key);
                    let mut facts = Vec::new();
                    let mut ready = false;
                    match &look {
                        Look::Loading => facts.push(
                            div()
                                .child(cx.t("agents.prAsk.merge.reading"))
                                .into_any_element(),
                        ),
                        Look::Failed(why) => facts.push(
                            div()
                                .text_color(colors.destructive)
                                .child(why.clone())
                                .into_any_element(),
                        ),
                        Look::Ready(look) => {
                            let short: String = look.head.chars().take(7).collect();
                            let checks = match &look.checks {
                                Checks::Green => cx.t_with(
                                    "agents.prAsk.merge.checksGreen",
                                    &Args::default().with("commit", short.clone()),
                                ),
                                Checks::Running => cx.t("agents.prAsk.merge.checksRunning"),
                                Checks::Failing(name) => cx.t_with(
                                    "agents.prAsk.merge.checksFailing",
                                    &Args::default().with("name", name.clone()),
                                ),
                                Checks::None => cx.t_with(
                                    "agents.prAsk.merge.checksNone",
                                    &Args::default().with("commit", short.clone()),
                                ),
                            };
                            facts.push(div().child(checks).into_any_element());
                            match look.held {
                                Some(wait) => facts.push(
                                    div()
                                        .text_color(colors.warning)
                                        .child(cx.t(wait))
                                        .into_any_element(),
                                ),
                                None => {
                                    ready = true;
                                    facts.push(
                                        div()
                                            .child(cx.t_with("agents.prAsk.merge.clean", &args))
                                            .into_any_element(),
                                    );
                                }
                            }
                            facts.push(
                                div()
                                    .child(cx.t(&format!(
                                        "pullRequests.merge.methods.{}.label",
                                        look.method
                                    )))
                                    .into_any_element(),
                            );
                        }
                    }
                    let refused = self.pr_ask.errors.get(&key).cloned();
                    let (not_now, now, root, number) = (
                        task_id.to_string(),
                        task_id.to_string(),
                        ask.root.clone(),
                        pr.number,
                    );
                    cards.push(Card {
                        id: format!("pr-ask-merge-{task_id}"),
                        face,
                        question: title,
                        pending: true,
                        facts,
                        said: refused.map(|why| {
                            (
                                cx.t_with(
                                    "agents.prAsk.merge.refused",
                                    &Args::default().with("reason", why),
                                ),
                                true,
                                None,
                            )
                        }),
                        buttons: vec![
                            Button::new(SharedString::from(format!(
                                "pr-ask-merge-not-now-{task_id}"
                            )))
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .disabled(busy)
                            .on_click(cx.listener(move |room, _, _, cx| {
                                room.answer_pr(&not_now, Some(number), Answer::NotNow, cx)
                            }))
                            .child(cx.t("agents.prAsk.notNow"))
                            .into_any_element(),
                            Button::new(SharedString::from(format!("pr-ask-merge-now-{task_id}")))
                                .size(ButtonSize::Sm)
                                .disabled(busy || !ready)
                                .on_click(cx.listener(move |room, _, _, cx| {
                                    room.merge_now(now.clone(), number, root.clone(), cx)
                                }))
                                .child(if busy {
                                    cx.t("agents.prAsk.merge.merging")
                                } else {
                                    cx.t("agents.prAsk.merge.now")
                                })
                                .into_any_element(),
                        ],
                    });
                }
                _ => {}
            }
        }
        cards
            .into_iter()
            .map(|card| self.draw_card(card, cx))
            .collect()
    }
}
