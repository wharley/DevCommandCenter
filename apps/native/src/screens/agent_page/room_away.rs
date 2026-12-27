//! "Enquanto você esteve fora" on top of the Coordinator's conversation
//! (the approved mockup's section 4, Compozy's): since the person last
//! looked, a strip of beats per agent (`data::away`) with the counts under
//! it, then what is the person's turn now — a task waiting on them, a
//! review done, a pull request or issue the check-in found, the space the
//! completed tasks take — as cards, and what went wrong folded in one line.
//! It takes the place of the inbox, the check-in, the day's recap and the
//! week's bulletin among the lines. "Marcar como visto" reads it all.

use chrono::Utc;
use gpui::{AnyElement, Context, FontWeight, Hsla, SharedString, div, prelude::*, px};

use super::room::TeamRoom;
use super::room_flow::{date_text, nearness};
use crate::agent::AgentAvatarView;
use crate::data::agents::AgentRecord;
use crate::data::away::{AgentBeats, Beat, Counts, beat_of_card, beat_of_line, fresh, strips};
use crate::data::check_ins::{CheckIn, CheckIns};
use crate::data::room_inbox::{CardKind, InboxCard};
use crate::data::team_room::Speaker;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon};
use dcc_core::domain::agent_guide::GUIDE_PRESET;

/// The "sua vez" cards shown before "Mostrar mais".
const FIRST_CARDS: usize = 3;

/// What is open in the block.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct AwayOpen {
    /// Every "sua vez" card, not the first few.
    pub more: bool,
    /// What went wrong, unfolded.
    pub errors: bool,
}

/// What the block shows now.
struct Away {
    strips: Vec<AgentBeats>,
    counts: Counts,
    cards: Vec<InboxCard>,
    checks: Vec<CheckIn>,
    errors: Vec<InboxCard>,
}

/// A card that is the person's turn: a task waiting on them, a review
/// done.
fn your_turn(card: &InboxCard) -> bool {
    matches!(
        card.kind,
        CardKind::TaskWaiting { .. }
            | CardKind::PrReview {
                running: false,
                failed: false,
                ..
            }
    )
}

fn failed(card: &InboxCard) -> bool {
    matches!(card.kind, CardKind::PrReview { failed: true, .. })
}

impl TeamRoom {
    fn away(&self, agents: &[AgentRecord], cx: &gpui::App) -> Away {
        let cards = self.cards(cx);
        let mut happened: Vec<(String, String, Beat)> = self
            .lines()
            .into_iter()
            .filter(|line| line.speaker == Speaker::Agent)
            .map(|line| {
                (
                    line.agent_id.clone(),
                    line.at.clone(),
                    beat_of_line(&line.text),
                )
            })
            .collect();
        // A task asked in a conversation reports there: its line counts.
        happened.extend(
            cards
                .iter()
                .filter(|card| !self.asked_in(card, cx))
                .filter_map(|card| {
                    Some((
                        card.agent_id.clone(),
                        card.at.clone(),
                        beat_of_card(&card.kind)?,
                    ))
                }),
        );
        // The Coordinator first, then the team as it is.
        let mut order: Vec<String> = agents
            .iter()
            .filter(|agent| agent.preset.as_deref() == Some(GUIDE_PRESET))
            .map(|agent| agent.id.clone())
            .collect();
        order.extend(
            agents
                .iter()
                .filter(|agent| agent.preset.as_deref() != Some(GUIDE_PRESET))
                .map(|agent| agent.id.clone()),
        );
        let (strips, counts) = strips(happened, &self.away_seen.seen_at, &order);
        let since = self.away_seen.seen_at.clone();
        let keep = |card: &InboxCard| {
            agents.iter().any(|agent| agent.id == card.agent_id)
                && fresh(card.unread, &card.at, &since)
        };
        Away {
            strips,
            counts,
            errors: cards
                .iter()
                .filter(|card| failed(card) && keep(card))
                .cloned()
                .collect(),
            cards: cards
                .into_iter()
                .filter(|card| your_turn(card) && keep(card))
                .collect(),
            checks: self
                .check_ins(cx)
                .into_iter()
                .filter(|check| fresh(check.unread, &check.at, &since))
                .collect(),
        }
    }

    /// "Marcar como visto": the beats start again from now and every card
    /// is read.
    fn mark_away_seen(&mut self, cx: &mut Context<Self>) {
        self.away_seen.mark(Utc::now());
        self.away_open = AwayOpen::default();
        if cx.has_global::<CheckIns>() {
            cx.update_global::<CheckIns, _>(|checks, _| checks.mark_all_read());
        }
        self.mark_all_read(cx);
    }

    /// "de ontem 19:10 até agora".
    fn away_window(&self, cx: &gpui::App) -> SharedString {
        use chrono::Timelike;
        let english = super::room_view::english(cx);
        let Ok(at) = chrono::DateTime::parse_from_rfc3339(&self.away_seen.seen_at) else {
            return SharedString::default();
        };
        let at = at.with_timezone(&chrono::Local);
        let today = chrono::Local::now().date_naive();
        let day = match nearness(at.date_naive(), today) {
            Some(key) => cx.t(key).to_lowercase(),
            None => date_text(at.date_naive(), today, english),
        };
        let clock = format!("{:02}:{:02}", at.hour(), at.minute());
        cx.t_with(
            "agents.away.window",
            &Args::default().with("when", format!("{day} {clock}")),
        )
    }

    /// The block, on the Coordinator's conversation; none when nothing
    /// happened since the last look.
    pub(super) fn away_block(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.is_here() {
            return None;
        }
        if self.focus.is_some() {
            return None;
        }
        let agents = self.list.model().agents.clone();
        let away = self.away(&agents, cx);
        let cleanup = self.cleanup_card(cx);
        if away.strips.is_empty()
            && away.cards.is_empty()
            && away.checks.is_empty()
            && away.errors.is_empty()
            && cleanup.is_none()
        {
            return None;
        }
        let colors = cx.theme().colors.clone();
        let head = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .debug_selector(|| "room-away".into())
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(colors.foreground)
                    .child(cx.t("agents.away.title")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(colors.muted_foreground)
                    .child(format!("· {}", self.away_window(cx))),
            )
            .child(
                div().debug_selector(|| "room-away-seen".into()).child(
                    Button::new("room-away-seen")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(|room, _, _, cx| room.mark_away_seen(cx)))
                        .child(cx.t("agents.away.seen")),
                ),
            );
        let tone = |beat: Beat| -> Hsla {
            match beat {
                Beat::Quiet => colors.muted_foreground.opacity(0.25),
                Beat::Told => colors.info,
                Beat::Need => crate::theme::tailwind::AMBER_500.hsla(),
                Beat::Error => colors.destructive,
            }
        };
        let strip_rows: Vec<AnyElement> =
            away.strips
                .iter()
                .filter_map(|strip| {
                    let agent = agents.iter().find(|agent| agent.id == strip.agent_id)?;
                    Some(
                        div()
                            .debug_selector({
                                let id = agent.id.clone();
                                move || format!("room-away-strip-{id}")
                            })
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .w(px(150.0))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(AgentAvatarView::new(
                                        SharedString::from(format!("room-away-face-{}", agent.id)),
                                        &agent.avatar,
                                        None,
                                        24.0,
                                    ))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(12.5))
                                            .text_color(colors.foreground)
                                            .child(agent.name.clone()),
                                    ),
                            )
                            .child(div().flex().gap(px(3.0)).children(strip.beats.iter().map(
                                |beat| {
                                    div()
                                        .w(px(10.0))
                                        .h(px(16.0))
                                        .rounded(px(3.0))
                                        .bg(tone(*beat))
                                },
                            )))
                            .into_any_element(),
                    )
                })
                .collect();
        let legend_item = |beat: Beat, key: &str, count: usize| {
            div()
                .flex()
                .items_center()
                .gap(px(5.0))
                .child(div().size(px(8.0)).rounded(px(2.0)).bg(tone(beat)))
                .child(format!("{} · {count}", cx.t(key)))
        };
        let legend = (away.counts.total() > 0).then(|| {
            div()
                .debug_selector(|| "room-away-legend".into())
                .flex()
                .flex_wrap()
                .gap(px(14.0))
                .text_size(px(11.5))
                .text_color(colors.muted_foreground)
                .child(legend_item(
                    Beat::Quiet,
                    "agents.away.quiet",
                    away.counts.quiet,
                ))
                .child(legend_item(
                    Beat::Told,
                    "agents.away.told",
                    away.counts.told,
                ))
                .child(legend_item(
                    Beat::Need,
                    "agents.away.need",
                    away.counts.need,
                ))
                .child(legend_item(
                    Beat::Error,
                    "agents.away.error",
                    away.counts.error,
                ))
        });
        // The person's turn: the agents' cards, then the check-in's, then
        // the space.
        let mut turn: Vec<AnyElement> = Vec::new();
        for (index, card) in away.cards.iter().enumerate() {
            if let Some(agent) = agents.iter().find(|agent| agent.id == card.agent_id) {
                turn.push(self.card_row(index, card, agent, cx));
            }
        }
        for (index, check) in away.checks.iter().enumerate() {
            turn.push(self.check_in_row(index, check, cx));
        }
        turn.extend(cleanup);
        let hidden = if self.away_open.more {
            0
        } else {
            turn.len().saturating_sub(FIRST_CARDS)
        };
        turn.truncate(turn.len() - hidden);
        let more = (hidden > 0).then(|| {
            div()
                .debug_selector(|| "room-away-more".into())
                .child(
                    Button::new("room-away-more")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(|room, _, _, cx| {
                            room.away_open.more = true;
                            cx.notify();
                        }))
                        .child(cx.t_with("agents.away.more", &Args::count(hidden as i64))),
                )
                .into_any_element()
        });
        let errors = (!away.errors.is_empty()).then(|| {
            let first = away.errors[0].clone();
            let open = self.away_open.errors;
            let mut fold = vec![
                div()
                    .id("room-away-errors")
                    .debug_selector(|| "room-away-errors".into())
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(2.0))
                    .cursor_pointer()
                    .text_size(px(12.0))
                    .text_color(colors.muted_foreground)
                    .on_click(cx.listener(|room, _, _, cx| {
                        room.away_open.errors = !room.away_open.errors;
                        cx.notify();
                    }))
                    .child(
                        Icon::new(if open {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        })
                        .size(12.0),
                    )
                    .child(cx.t_with("agents.away.wrong", &Args::count(away.errors.len() as i64)))
                    .child(div().flex_1())
                    .child(div().truncate().child(first.title.clone()))
                    .into_any_element(),
            ];
            if open {
                for (index, card) in away.errors.iter().enumerate() {
                    if let Some(agent) = agents.iter().find(|agent| agent.id == card.agent_id) {
                        fold.push(self.card_row(1000 + index, card, agent, cx));
                    }
                }
            }
            div().flex().flex_col().gap(px(8.0)).children(fold)
        });
        Some(
            div()
                .id("room-away-block")
                .flex()
                .flex_col()
                .gap(px(12.0))
                .mt(px(12.0))
                .max_h(px(380.0))
                .overflow_y_scroll()
                .child(head)
                .when(!strip_rows.is_empty(), |block| {
                    block.child(div().flex().flex_col().gap(px(6.0)).children(strip_rows))
                })
                .children(legend)
                .when(!turn.is_empty(), |block| {
                    block.child(div().flex().flex_col().gap(px(8.0)).children(turn))
                })
                .children(more)
                .children(errors)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(kind: CardKind) -> InboxCard {
        InboxCard {
            key: "k".into(),
            agent_id: "rev".into(),
            kind,
            title: "acme/app#208".into(),
            trigger: None,
            at: "2026-12-11T10:00:00Z".into(),
            unread: true,
        }
    }

    fn review(failed: bool, running: bool) -> CardKind {
        CardKind::PrReview {
            pr_id: "p".into(),
            failed,
            running,
            reason: None,
            verdict: None,
            sent: None,
            not_sent: None,
        }
    }

    #[test]
    fn a_wait_or_a_review_done_is_the_persons_turn_a_failure_folds() {
        let waiting = CardKind::TaskWaiting {
            workspace_id: "w".into(),
            session_id: "s".into(),
        };
        assert!(your_turn(&card(waiting)));
        assert!(your_turn(&card(review(false, false))));
        assert!(!your_turn(&card(review(false, true))), "still running");
        assert!(!your_turn(&card(review(true, false))));
        assert!(failed(&card(review(true, false))));
        let done = CardKind::TaskResult {
            workspace_id: "w".into(),
            session_id: "s".into(),
            completed_at: "2026-12-11T10:00:00Z".into(),
        };
        assert!(!your_turn(&card(done)), "a result is a beat, not a card");
    }
}
