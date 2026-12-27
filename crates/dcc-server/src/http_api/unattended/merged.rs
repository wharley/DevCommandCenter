//! Closing the loop of a task an agent opened
//! (`dcc_core::domain::task_shipped`) on a computer without a window: the
//! search says which of the person's pull requests merged, so no `gh` is
//! added to notice it; then DCC reads whether the merge reached production,
//! for half an hour at most, and tells the agent the work started with.

use std::collections::BTreeMap;
use std::sync::Arc;

use chrono::{SecondsFormat, Utc};
use dcc_core::domain::task_shipped::{shipped_prompt, Outcome};
use dcc_core::ports::WorkspaceRepo;
use dcc_infra::db::SqliteWorkspaceRepo;
use dcc_tauri::commands::pr_hub_merged::{link, PullRequestHubOwn};
use dcc_tauri::commands::pr_shipped::{pull_request_shipped_with_state, PullRequestShippedInput};
use dcc_tauri::task_shipped::{next, Entry, Kept, Next, ShippedStore};

use super::super::HttpBackend;
use super::told::{may_hear, tell};
use super::Unattended;

fn stamp() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub(super) async fn arrived(
    backend: &Arc<HttpBackend>,
    state: &Arc<Unattended>,
    own: &[PullRequestHubOwn],
) {
    let mut store = ShippedStore::load(Some(state.app_data.join("shipped.json")));
    if !own.is_empty() {
        let (db_path, mut linked) = (backend.workspace.db_path.clone(), own.to_vec());
        let linked = tokio::task::spawn_blocking(move || {
            link(&db_path, &mut linked);
            linked
        })
        .await
        .unwrap_or_default();
        for (task, pr) in settled(state, &linked) {
            if store.tasks.contains_key(&task) || store.is_old(pr.merged_at.as_deref()) {
                continue;
            }
            if let Some(entry) = wait_for(backend, &task, pr.number).await {
                store.set(&task, entry);
            }
        }
    }
    for (task, since, kept) in store.waiting() {
        let Some(kept) = kept else {
            continue;
        };
        if let Some(entry) = look(backend, &task, &since, &kept).await {
            match entry {
                Some(entry) => store.set(&task, entry),
                None => {
                    store.tasks.remove(&task);
                }
            }
        }
    }
}

/// The tasks whose pull request merged, by what tied them while it was
/// open; the open ones are followed from now on.
fn settled<'a>(
    state: &Unattended,
    own: &'a [PullRequestHubOwn],
) -> Vec<(String, &'a PullRequestHubOwn)> {
    let open: BTreeMap<String, String> = own
        .iter()
        .filter(|pr| pr.merged_at.is_none())
        .filter_map(|pr| Some((pr.url.clone(), pr.workspace_id.clone()?)))
        .collect();
    state.marks(|marks| {
        let merged = own
            .iter()
            .filter(|pr| pr.merged_at.is_some())
            .filter_map(|pr| {
                let task = marks.task_of(&pr.url).map(str::to_string);
                Some((task.or_else(|| pr.workspace_id.clone())?, pr))
            })
            .collect();
        marks.follow(open, |url| own.iter().any(|pr| pr.url == url));
        merged
    })
}

/// The wait for a merged task's deployment; done at once when no agent
/// opened it. None when it could not be read.
async fn wait_for(backend: &HttpBackend, task: &str, number: u32) -> Option<Entry> {
    let (db_path, id) = (backend.workspace.db_path.clone(), task.to_string());
    let origin = tokio::task::spawn_blocking(move || crate::task_origin::read(&db_path, &id))
        .await
        .ok()?
        .ok()?;
    if origin.origin.is_none() {
        return Some(Entry::Done { at: stamp() });
    }
    let workspace = SqliteWorkspaceRepo::open(&backend.workspace.db_path)
        .ok()?
        .get_workspace(&dcc_core::domain::workspace::WorkspaceId(task.to_string()))
        .await
        .ok()??;
    Some(Entry::Waiting {
        since: stamp(),
        task: Some(Kept {
            name: workspace.name.unwrap_or_default(),
            root: workspace.root_path,
            number,
        }),
    })
}

/// Reads where a waiting task's merge stands. `None`: it waits on;
/// `Some(None)`: forgotten; `Some(Some(_))`: settled.
async fn look(
    backend: &Arc<HttpBackend>,
    task: &str,
    since: &str,
    kept: &Kept,
) -> Option<Option<Entry>> {
    let input = PullRequestShippedInput {
        workspace_root: kept.root.clone(),
        number: kept.number,
        forge_login: None,
    };
    let read = match pull_request_shipped_with_state(&backend.workspace, input).await {
        Ok(read) => read,
        Err(error) => {
            eprintln!("[DCC][unattended] shipped {task}: {error}");
            return None;
        }
    };
    let outcome = match next(&read.shipped, since, Utc::now()) {
        Next::Wait => return None,
        Next::Forget => return Some(None),
        Next::Tell(outcome) => outcome,
    };
    news(backend, task, kept, &outcome)
        .await
        .then(|| Some(Entry::Done { at: stamp() }))
}

/// Tells the agent the work started with; false while it is held (the
/// quiet hours, its brake), to be told later.
async fn news(backend: &Arc<HttpBackend>, task: &str, kept: &Kept, outcome: &Outcome) -> bool {
    let (db_path, id) = (backend.workspace.db_path.clone(), task.to_string());
    let read = tokio::task::spawn_blocking(move || crate::task_origin::read(&db_path, &id)).await;
    let Ok(Ok(read)) = read else {
        return false;
    };
    // The agent's conversation was deleted, or the agent: nobody to tell.
    let Some(origin) = read.origin else {
        return true;
    };
    let Some(first) = origin.steps.first() else {
        return true;
    };
    if !matches!(
        backend.sessions.resident_agent(&first.agent_id),
        Ok(Some(_))
    ) {
        return true;
    }
    if !may_hear(backend, &first.agent_id) {
        return false;
    }
    let request = format!("#{}", kept.number);
    let prompt = shipped_prompt(&kept.name, &request, outcome, &origin);
    let (backend, agent) = (backend.clone(), first.agent_id.clone());
    crate::runtime::spawn(async move { tell(&backend, &agent, prompt).await });
    true
}
