//! What the agents asked DCC to watch (`dcc_core::domain::agent_watch`):
//! read from DCC's database with the routines, once a minute, into a global
//! the agent's page reads; "Remover" goes through the desktop API. Checking
//! them is the server's clock, with or without this window.

use dcc_core::domain::agent_watch::{AgentWatch, WatchTarget};
use gpui::Global;
use serde_json::json;

use crate::data::agent_place::own;
use crate::data::desktop_api::{ApiError, DesktopApi, encode};

#[derive(Default)]
pub struct Watches {
    pub list: Vec<AgentWatch>,
}

impl Global for Watches {}

impl Watches {
    pub fn of<'a>(&'a self, agent_id: &'a str) -> impl Iterator<Item = &'a AgentWatch> {
        self.list.iter().filter(move |watch| watch.agent_id == agent_id)
    }
}

pub fn read() -> Vec<AgentWatch> {
    let db = crate::data::loader::database_path();
    dcc_infra::db::SqliteSessionRepo::open_read_only(&db)
        .and_then(|repo| repo.list_agent_watches())
        .unwrap_or_default()
}

/// The key and arguments of a watch's title ("Checks do PR #12").
pub fn title(watch: &AgentWatch) -> (&'static str, Vec<(&'static str, String)>) {
    match &watch.target {
        WatchTarget::PrChecks { repository, number } => (
            "agents.watches.pr",
            vec![("number", number.to_string()), ("repository", repository.clone())],
        ),
        WatchTarget::BranchHead { branch, remote, .. } => (
            "agents.watches.branch",
            vec![(
                "branch",
                match remote {
                    Some(remote) => format!("{remote}/{branch}"),
                    None => branch.clone(),
                },
            )],
        ),
        WatchTarget::Url { url } => (
            "agents.watches.url",
            vec![("host", host_of(url))],
        ),
        WatchTarget::CheckBack { at } => (
            "agents.watches.checkBack",
            vec![("time", local_time(at))],
        ),
    }
}

fn host_of(url: &str) -> String {
    url.trim_start_matches("https://")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(url)
        .to_string()
}

fn local_time(at: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(at)
        .map(|at| at.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_default()
}

/// Where it stands, in its own words ("checks: pending · merge: blocked").
pub fn now_line(watch: &AgentWatch) -> Option<String> {
    let value = watch.state.value.as_ref()?;
    let order = ["checks", "merge", "pr", "head", "status"];
    let parts: Vec<String> = order
        .iter()
        .filter_map(|key| value.get(*key).map(|found| format!("{key}: {found}")))
        .collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

impl DesktopApi {
    pub fn delete_watch(&self, agent_id: &str, id: &str) -> Result<(), ApiError> {
        self.post(
            &format!(
                "/api/v1/agents/{}/watches/{}/delete",
                encode(own(agent_id)),
                encode(id)
            ),
            &json!({}),
        )
        .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::agent_watch::{WatchState, WatchValue};

    #[test]
    fn a_watch_reads_as_what_and_where_it_stands() {
        let mut watch = AgentWatch {
            id: "w".into(),
            agent_id: "a".into(),
            session_id: "s".into(),
            target: WatchTarget::PrChecks { repository: "acme/app".into(), number: 12 },
            note: String::new(),
            every_minutes: 5,
            created_at: String::new(),
            state: WatchState::default(),
        };
        assert_eq!(title(&watch).0, "agents.watches.pr");
        assert_eq!(now_line(&watch), None);
        watch.state.value = Some(WatchValue::from([
            ("pr".to_string(), "open".to_string()),
            ("checks".to_string(), "pending".to_string()),
            ("merge".to_string(), "blocked".to_string()),
        ]));
        assert_eq!(now_line(&watch).unwrap(), "checks: pending · merge: blocked · pr: open");
        watch.target = WatchTarget::Url { url: "https://status.acme.com/api?x=1".into() };
        assert_eq!(title(&watch).1[0].1, "status.acme.com");
    }
}
