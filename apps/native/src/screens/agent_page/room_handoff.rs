//! Passing the turn in the team room: an agent ends its answer with a line
//! that names a teammate ("@Pesquisador pode comparar as filas?",
//! `dcc_core::domain::team_room::handoff`); under that answer the room asks
//! the person "Passar a vez" or "Ignorar". Only the person's click sends it,
//! to the teammate's own conversation, with what the first agent said. A
//! pass DCC makes itself (`agent_chain`) takes a few seconds: meanwhile the
//! bar does not ask, and it asks only if that pass did not go. The passed
//! message shows as one line.

use std::time::Duration;

use dcc_core::domain::agent_chain::next_step;
use dcc_core::domain::agent_guide::GUIDE_PRESET;
use dcc_core::domain::session::SessionEventKind;
use dcc_core::domain::team_room::{Teammate, handoff, handoff_prompt};
use dcc_tauri::agent_pass_claims::{PassedBy, claim, release};
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::room::TeamRoom;
use super::room_family::{Sys, sys_line};
use crate::data::agents::AgentRecord;
use crate::data::room_handoffs::Handled;
use crate::data::team_room::RoomLine;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant};

/// How long DCC's own pass may take before the person is asked.
const OWN_PASS: Duration = Duration::from_secs(60);

/// Whether an answer given at `at` is recent enough for DCC to be passing
/// it. The clock may be a machine's, a little ahead of this one.
fn just_answered(at: &str, now: chrono::DateTime<chrono::Utc>) -> bool {
    chrono::DateTime::parse_from_rfc3339(at).is_ok_and(|at| {
        (now - at.with_timezone(&chrono::Utc)).num_seconds().abs() < OWN_PASS.as_secs() as i64
    })
}

impl TeamRoom {
    /// Whether DCC passes `line` (an answer of `author`) to `to` itself, by
    /// the chain's own rule.
    fn passes_itself(&self, line: &RoomLine, author: &AgentRecord, to: &AgentRecord) -> bool {
        let prompt = self
            .feeds
            .iter()
            .find(|feed| feed.session_id == line.session_id)
            .and_then(|feed| {
                feed.events.iter().find_map(|event| match &event.kind {
                    SessionEventKind::TurnStarted {
                        turn_id, prompt, ..
                    } if line.key == format!("{}:{}", line.session_id, turn_id.0) => {
                        Some(prompt.as_str())
                    }
                    _ => None,
                })
            })
            .unwrap_or_default();
        // The Coordinator may call every teammate but the Reviewer.
        let all = [to.id.clone()];
        let may_call: &[String] = match author.preset.as_deref() {
            Some(GUIDE_PRESET) => &all,
            _ => &author.may_call,
        };
        next_step(prompt, may_call, &to.id, to.preset.as_deref()).is_some()
    }

    /// Looks again once DCC's own pass had its time, so the question shows
    /// if the pass did not go.
    pub(super) fn look_again_for_passes(&self, cx: &mut Context<Self>) {
        let now = chrono::Utc::now();
        let recent = self
            .feeds
            .iter()
            .filter_map(|feed| feed.lines.last())
            .any(|line| line.text.contains('@') && just_answered(&line.at, now));
        if !recent {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(OWN_PASS + Duration::from_secs(1))
                .await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    /// The teammate `line` (an agent's answer) suggests, and its request.
    pub(crate) fn suggested(
        &self,
        line: &RoomLine,
        agents: &[AgentRecord],
    ) -> Option<(AgentRecord, String)> {
        let team: Vec<Teammate<'_>> = agents
            .iter()
            .map(|agent| Teammate {
                id: &agent.id,
                name: &agent.name,
                preset: agent.preset.as_deref(),
            })
            .collect();
        let (mate, request) = handoff(&line.text, &team, &line.agent_id)?;
        let agent = agents.iter().find(|agent| agent.id == mate.id)?.clone();
        Some((agent, request))
    }

    /// "Passar a vez": the request goes to the teammate with what `from` said.
    pub(crate) fn pass_turn(&mut self, line: &RoomLine, from: &str, cx: &mut Context<Self>) {
        let agents = self.team(cx).to_vec();
        let Some((to, request)) = self.suggested(line, &agents) else {
            return;
        };
        let prompt = handoff_prompt(from, &to.name, &request, &line.text);
        let sent = if self.is_here() {
            // DCC may be passing it at this moment (`agent_pass_claims`).
            if !claim(&line.key, PassedBy::Person) {
                cx.notify();
                return;
            }
            let sent = self.deliver(to, prompt, None, cx);
            if !sent {
                release(&line.key);
            }
            sent
        } else {
            self.pass_on_machine(to, prompt, line.key.clone(), cx)
        };
        if sent {
            self.handoffs.set(&line.key, Handled::Passed);
            cx.notify();
        }
    }

    /// Whether DCC passed the answer `key` on by itself (`agent_chain`).
    fn auto_passed(&self, key: &str) -> bool {
        self.feeds.iter().flat_map(|feed| &feed.lines).any(|line| {
            line.speaker == crate::data::team_room::Speaker::Person
                && dcc_core::domain::agent_chain::passed_answer(&line.text) == Some(key)
        })
    }

    pub(crate) fn ignore_handoff(&mut self, key: &str, cx: &mut Context<Self>) {
        self.handoffs.set(key, Handled::Ignored);
        cx.notify();
    }

    /// Under an answer that suggests a teammate: the question, or what the
    /// person did with it.
    pub(super) fn handoff_bar(
        &self,
        index: usize,
        line: &RoomLine,
        author: &AgentRecord,
        agents: &[AgentRecord],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (to, request) = self.suggested(line, agents)?;
        let colors = cx.theme().colors.clone();
        let args = Args::default()
            .with("agent", author.name.clone())
            .with("teammate", to.name.clone());
        let bar = div()
            .debug_selector(move || format!("room-handoff-{index}"))
            .ml(px(38.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(12.0))
            .border_1()
            .border_color(colors.border.opacity(0.7))
            .text_size(px(12.0))
            .text_color(colors.muted_foreground);
        if self.auto_passed(&line.key) {
            return Some(
                bar.child(cx.t_with("agents.room.handoff.autoPassed", &args))
                    .into_any_element(),
            );
        }
        match self.handoffs.get(&line.key) {
            Some(Handled::Ignored) => None,
            Some(Handled::Passed) => Some(
                bar.child(cx.t_with("agents.room.handoff.passed", &args))
                    .into_any_element(),
            ),
            // On its way: no question meanwhile.
            None if just_answered(&line.at, chrono::Utc::now())
                && self.passes_itself(line, author, &to) =>
            {
                None
            }
            None => {
                let (pass_line, ignore_key) = (line.clone(), line.key.clone());
                let from = author.name.clone();
                Some(
                    bar.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(colors.foreground)
                                    .child(cx.t_with("agents.room.handoff.suggests", &args)),
                            )
                            .child(div().truncate().child(request)),
                    )
                    .child(
                        Button::new(SharedString::from(format!("room-handoff-ignore-{index}")))
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(move |room, _, _, cx| {
                                room.ignore_handoff(&ignore_key, cx)
                            }))
                            .child(cx.t("agents.room.handoff.ignore")),
                    )
                    .child(
                        Button::new(SharedString::from(format!("room-handoff-pass-{index}")))
                            .size(ButtonSize::Sm)
                            .disabled(self.sending)
                            .on_click(cx.listener(move |room, _, _, cx| {
                                room.pass_turn(&pass_line, &from, cx)
                            }))
                            .child(cx.t("agents.room.handoff.pass")),
                    )
                    .into_any_element(),
                )
            }
        }
    }

    /// A message passed to a teammate, as its system line ("→ QA foi
    /// chamado por Frontend").
    pub(super) fn passed_line(
        &self,
        index: usize,
        heading: &str,
        automatic: bool,
        agents: &[AgentRecord],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (from, to) = handoff_names(heading);
        let mut text = cx.t_with(
            "agents.room.sys.called",
            &Args::default().with("from", from.to_string()),
        );
        if automatic {
            text = format!("{text} · {}", cx.t("agents.room.handoff.automatic")).into();
        }
        sys_line(
            Sys {
                id: format!("room-passed-{index}").into(),
                face: face_of(agents, to),
                name: to.to_string().into(),
                text,
                bad: false,
                action: None,
            },
            cx,
        )
    }

    /// A chain's result going back to the agent it started with ("→ Dev
    /// devolveu para Suporte").
    pub(super) fn returned_line(
        &self,
        index: usize,
        heading: &str,
        agents: &[AgentRecord],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (from, to) = handoff_names(heading);
        let text = cx.t_with(
            "agents.room.sys.returned",
            &Args::default().with("to", to.to_string()),
        );
        sys_line(
            Sys {
                id: format!("room-returned-{index}").into(),
                face: face_of(agents, from),
                name: from.to_string().into(),
                text,
                bad: false,
                action: None,
            },
            cx,
        )
    }
}

/// `↪ Dev → Suporte: …` as (Dev, Suporte).
fn handoff_names(heading: &str) -> (&str, &str) {
    let heading = heading.trim_start_matches(dcc_core::domain::team_room::HANDOFF_MARK);
    let names = heading.split_once(": ").map_or(heading, |(names, _)| names);
    let (from, to) = names.split_once(" → ").unwrap_or((names, ""));
    (from.trim(), to.trim())
}

/// The face of the agent called `name`, if it is on the team.
fn face_of(agents: &[AgentRecord], name: &str) -> Option<dcc_core::domain::agent::AgentAvatar> {
    agents
        .iter()
        .find(|agent| agent.name == name)
        .map(|agent| agent.avatar.clone())
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::super::room_list_tests::room_with_lines;
    use crate::data::agents::AgentState;
    use crate::data::team_room::{RoomLine, Speaker};

    #[gpui::test]
    fn a_chains_result_coming_back_is_one_line(cx: &mut TestAppContext) {
        let line = |index: usize, speaker: Speaker, text: String| RoomLine {
            key: format!("l-{index}"),
            agent_id: "dev".into(),
            session_id: "s-geral".into(),
            speaker,
            text,
            at: format!("2026-11-10T10:0{index}:00Z"),
            receipt: None,
            tasks: Vec::new(),
            steps: Default::default(),
        };
        let back = dcc_core::domain::agent_chain::return_prompt(
            "QA",
            "Dev",
            "Testei e passou.",
            "s-qa:t-1",
            None,
        );
        let (_page, _room, cx) = room_with_lines(
            cx,
            vec![
                line(0, Speaker::Person, back),
                line(1, Speaker::Agent, "O QA testou e passou.".into()),
            ],
            AgentState::Idle,
        );
        // Not the person's words, not a pass: its own line, then the answer
        // that closes it.
        assert!(cx.debug_bounds("room-returned-0").is_some());
        assert!(cx.debug_bounds("room-said-0").is_none());
        assert!(cx.debug_bounds("room-passed-0").is_none());
        assert!(cx.debug_bounds("room-answer-1").is_some());
    }

    #[test]
    fn a_handoffs_heading_names_who_passed_and_who_got_it() {
        assert_eq!(
            super::handoff_names("↪ Dev → Suporte: returned"),
            ("Dev", "Suporte")
        );
        assert_eq!(super::handoff_names("↪ Revisor → QA"), ("Revisor", "QA"));
    }
}
