//! Which tasks' agents are in their Browser now: each operation an agent
//! runs on its task's page keeps the task's row showing it until
//! [`AGENT_LEASE`] after the last one, on screen or behind another task
//! (longer than the page stays drawn out of view: between an agent's
//! calls the row keeps saying it is there).

use std::collections::{BTreeSet, HashMap};
use std::time::Instant;

use gpui::{Context, Entity};

use super::Shell;
use crate::screens::browser::BrowserSurface;

/// How long a task's row says its agent is in the Browser after an operation.
pub(super) const AGENT_LEASE: std::time::Duration = std::time::Duration::from_secs(10);

/// When each task's agent last ran an operation on its page.
#[derive(Default)]
pub(super) struct BrowserAgents {
    last: HashMap<String, Instant>,
}

impl BrowserAgents {
    /// The task's agent ran an operation at `now`; true when it was not
    /// shown as in the Browser yet.
    fn worked(&mut self, task_id: String, now: Instant) -> bool {
        self.last.insert(task_id, now).is_none()
    }

    /// Tasks quiet for [`AGENT_LEASE`] by `now` leave; true when any did.
    fn expire(&mut self, now: Instant) -> bool {
        let before = self.last.len();
        self.last
            .retain(|_, last| now.saturating_duration_since(*last) < AGENT_LEASE);
        before != self.last.len()
    }

    pub(super) fn tasks(&self) -> BTreeSet<String> {
        self.last.keys().cloned().collect()
    }
}

impl Shell {
    /// A task's agent ran an operation on its Browser.
    pub(super) fn browser_agent_worked(
        &mut self,
        surface: &Entity<BrowserSurface>,
        cx: &mut Context<Self>,
    ) {
        let task_id = surface.read(cx).request.workspace_id.clone();
        let now = cx.background_executor().now();
        if self.browser.agents.worked(task_id, now) {
            self.sync_browser_agents(cx);
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AGENT_LEASE).await;
            let _ = this.update(cx, |shell, cx| shell.expire_browser_agents(cx));
        })
        .detach();
    }

    pub(super) fn expire_browser_agents(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        if self.browser.agents.expire(now) {
            self.sync_browser_agents(cx);
        }
    }

    fn sync_browser_agents(&mut self, cx: &mut Context<Self>) {
        let tasks = self.browser.agents.tasks();
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.set_browser_agents(tasks, cx));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_task_shows_its_agent_until_the_lease_after_the_last_operation() {
        let start = Instant::now();
        let mut agents = BrowserAgents::default();
        assert!(agents.worked("a".into(), start));
        assert!(!agents.worked("a".into(), start + Duration::from_secs(6)));
        assert!(agents.worked("b".into(), start + Duration::from_secs(7)));

        // A's first operation is past the lease, its last is not.
        assert!(!agents.expire(start + AGENT_LEASE + Duration::from_secs(1)));
        assert_eq!(agents.tasks(), BTreeSet::from(["a".into(), "b".into()]));

        assert!(agents.expire(start + Duration::from_secs(6) + AGENT_LEASE));
        assert_eq!(agents.tasks(), BTreeSet::from(["b".into()]));
        assert!(agents.expire(start + Duration::from_secs(7) + AGENT_LEASE));
        assert!(agents.tasks().is_empty());
    }

    #[gpui::test]
    fn the_row_of_a_task_behind_another_shows_its_agent_in_the_browser(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::screens::browser::BrowserEvent;
        use crate::screens::shell::browser_kept_tests::{fake_pages, open_task_browser, show_task};

        let (shell, cx, _dir) = crate::screens::shell::tests::open_shell(cx, Default::default());
        fake_pages(&shell, cx);
        open_task_browser(&shell, "a", cx);
        let surface = shell.read_with(cx, |shell, _| {
            shell.browser.open.as_ref().unwrap().surface.clone()
        });
        show_task(&shell, "b", cx);
        let sidebar = shell.read_with(cx, |shell, _| shell.sidebar.clone());
        let in_browser = |cx: &mut gpui::VisualTestContext| {
            sidebar.read_with(cx, |sidebar, _| {
                (sidebar.agent_in_browser("a"), sidebar.agent_in_browser("b"))
            })
        };
        assert_eq!(in_browser(cx), (false, false));

        surface.update(cx, |_, cx| cx.emit(BrowserEvent::AgentAtWork));
        cx.run_until_parked();
        assert_eq!(in_browser(cx), (true, false));

        cx.executor()
            .advance_clock(AGENT_LEASE - Duration::from_secs(1));
        surface.update(cx, |_, cx| cx.emit(BrowserEvent::AgentAtWork));
        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        assert_eq!(in_browser(cx), (true, false), "the last operation counts");

        cx.executor().advance_clock(AGENT_LEASE);
        cx.run_until_parked();
        assert_eq!(in_browser(cx), (false, false));
    }
}
