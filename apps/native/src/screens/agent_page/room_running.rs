//! What is going on now, under the team's conversation, the way Slack shows
//! who is typing: the tasks the agents opened from their conversations that
//! still run ("Dev · “Investigar…” 2:14 · Editando checkout.tsx"), and every
//! agent at work in a task however it got there — a trigger included
//! ("Gatilho · CI falhou · Revisor · “Código de rastreio”").
//! Each shows live until the turn ends (`room_task_live`), a click opening
//! it; the result card takes its place.

use gpui::{AnyElement, Context};

use super::room::{RoomEvent, TeamRoom};
use super::room_family::{Sys, sys_line};
use super::room_task_live::TaskRun;
use crate::data::agent_triggers::AgentTriggers;
use crate::data::agents::AgentRecord;
use crate::i18n::{Args, Translate};
use crate::screens::sidebar::{AgentAtWork, RunningTask};

/// "3 min", "1 h 5 min"; under a minute, "agora".
pub(crate) fn elapsed(started_at: Option<&str>, now_ms: i64) -> Option<String> {
    let started = crate::data::time::parse_ms(started_at?)?;
    let minutes = (now_ms - started).max(0) / 60_000;
    Some(match minutes {
        0 => String::new(),
        1..=59 => format!("{minutes} min"),
        _ => format!("{} h {} min", minutes / 60, minutes % 60),
    })
}

impl TeamRoom {
    /// The name of a task's project, by its folder (a machine's too), for
    /// the lines and cards that say where.
    pub(super) fn project_name(&self, task_id: &str, cx: &gpui::App) -> String {
        let sidebar = self.sidebar.read(cx);
        sidebar
            .tasks()
            .iter()
            .find(|task| task.id == task_id)
            .and_then(|task| sidebar.project_for(task))
            .map(|project| project.display_name.clone())
            .unwrap_or_default()
    }

    /// The running tasks opened from the agents' conversations.
    pub(super) fn running_here(&self, cx: &gpui::App) -> Vec<RunningTask> {
        self.sidebar
            .read(cx)
            .running_agent_tasks()
            .into_iter()
            .filter(|task| {
                let asked_here = self
                    .feeds
                    .iter()
                    .any(|feed| feed.session_id == task.session_id);
                self.shows(&task.agent_id) && asked_here
            })
            .collect()
    }

    pub(super) fn running_rows(
        &self,
        agents: &[AgentRecord],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        for (index, task) in self.running_here(cx).into_iter().enumerate() {
            let Some(agent) = agents.iter().find(|agent| agent.id == task.agent_id) else {
                continue;
            };
            let id = task.task_id.clone();
            let open = id.clone();
            let Some(card) = self.task_row(
                TaskRun {
                    key: format!("room-running-{index}"),
                    agent,
                    task_name: task.name,
                    task_id: id.clone(),
                    session_id: task.task_session_id,
                    started_at: task.started_at,
                    chip: None,
                },
                move |_, cx| cx.emit(RoomEvent::OpenTask(open.clone())),
                cx,
            ) else {
                continue;
            };
            // "→ Dev está nisso · vendeagora-app", then its card.
            let project = self.project_name(&id, cx);
            rows.push(sys_line(
                Sys {
                    id: format!("room-on-it-{index}").into(),
                    face: Some(agent.avatar.clone()),
                    name: agent.name.clone().into(),
                    text: if task.continued {
                        cx.t("agents.room.sys.continued")
                    } else if project.is_empty() {
                        cx.t("agents.room.sys.onItHere")
                    } else {
                        cx.t_with(
                            "agents.room.sys.onIt",
                            &Args::default().with("project", project),
                        )
                    },
                    bad: false,
                    action: None,
                },
                cx,
            ));
            rows.push(card);
        }
        rows
    }
}

impl TeamRoom {
    /// The agents at work in a task, besides the ones opened here.
    pub(super) fn at_work_here(&self, cx: &gpui::App) -> Vec<AgentAtWork> {
        let opened: Vec<String> = self
            .running_here(cx)
            .into_iter()
            .map(|task| task.task_id)
            .collect();
        self.sidebar
            .read(cx)
            .agents_at_work()
            .into_iter()
            .filter(|work| self.shows(&work.agent_id) && !opened.contains(&work.task_id))
            .collect()
    }

    pub(super) fn at_work_rows(
        &self,
        agents: &[AgentRecord],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let now = chrono::Utc::now().timestamp_millis();
        let runs = cx
            .try_global::<AgentTriggers>()
            .map(|triggers| triggers.runs().to_vec())
            .unwrap_or_default();
        self.at_work_here(cx)
            .into_iter()
            .enumerate()
            .filter_map(|(index, work)| {
                let agent = agents.iter().find(|agent| agent.id == work.agent_id)?;
                let started = work
                    .started_at
                    .as_deref()
                    .and_then(crate::data::time::parse_ms)
                    .unwrap_or(now);
                let chip =
                    crate::data::room_inbox::woken_by(&runs, &agent.id, &work.task_id, started)
                        .map(|trigger| cx.t(&format!("agents.room.card.trigger.{}", trigger.id())));
                let (task, session) = (work.task_id.clone(), work.session_id.clone());
                self.task_row(
                    TaskRun {
                        key: format!("room-at-work-{index}"),
                        agent,
                        task_name: work.task_name,
                        task_id: work.task_id,
                        session_id: Some(work.session_id),
                        started_at: work.started_at,
                        chip,
                    },
                    move |_, cx| {
                        cx.emit(RoomEvent::OpenSession {
                            task_id: task.clone(),
                            session_id: session.clone(),
                        })
                    },
                    cx,
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_time_running_reads_short() {
        let start = "2026-11-10T12:00:00Z";
        let at = |minutes: i64| crate::data::time::parse_ms(start).unwrap() + minutes * 60_000;
        assert_eq!(super::elapsed(Some(start), at(0)).as_deref(), Some(""));
        assert_eq!(
            super::elapsed(Some(start), at(12)).as_deref(),
            Some("12 min")
        );
        assert_eq!(
            super::elapsed(Some(start), at(65)).as_deref(),
            Some("1 h 5 min")
        );
        assert_eq!(super::elapsed(None, at(1)), None);
    }
}
