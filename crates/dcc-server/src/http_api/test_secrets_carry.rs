//! What a machine's tests sign in with, sent by the person from this
//! computer (`docs/mockups/testar-na-vps-e-no-celular.html`, 1, local): a
//! test account, or what they decided of an environment. Nothing goes by
//! itself. It is read when it goes, over the encrypted channel, and the
//! machine keeps it in a file only DCC's user reads (`credential_store`).
//!
//! `POST /api/v1/machine/test-secrets` is the machine's side, for a paired
//! computer and never a phone (`remote_connector::path_allowed_for`); it
//! says which it has and of which revision, and no secret ever comes back.

use std::collections::HashMap;

use dcc_core::ports::RepositoryRepo;
use dcc_infra::db::SqliteWorkspaceRepo;
use dcc_infra::test_accounts::{self, TestAccount};
use dcc_infra::test_environments::{self, KeptEnvironment};

use super::machine_lists::{lists, Reach};
use super::machine_tasks::{machine_json, operator};
use super::memory_exchange::shared;
use super::test_accounts::project_of;
use super::*;
use crate::test_account_store::store;

pub(super) const THERE: &str = "/api/v1/machine/test-secrets";
const MAX_NAMES: usize = 40;

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/testing/machines", post(look))
        .route("/api/v1/machines/:id/test-secrets", post(act))
        .route(THERE, post(there))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    Account,
    Environment,
}

/// Which project: a task of this computer's, or the project's folder here
/// (the page is on a machine's task).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[derive(Default)]
struct Project {
    workspace_id: String,
    project_root: String,
}

async fn project_id(backend: &HttpBackend, project: &Project) -> Result<String, HttpApiError> {
    if !project.workspace_id.is_empty() {
        return project_of(backend, &project.workspace_id).await;
    }
    let root = project.project_root.trim_end_matches('/');
    repositories(backend)
        .await?
        .into_iter()
        .find(|one| !root.is_empty() && one.root_path.trim_end_matches('/') == root)
        .map(|one| one.project_id.0)
        .ok_or_else(|| HttpApiError::not_found("this project is not on this computer"))
}

async fn repositories(
    backend: &HttpBackend,
) -> Result<Vec<dcc_core::domain::repository::Repository>, HttpApiError> {
    SqliteWorkspaceRepo::open(backend.sessions.database_file())
        .map_err(|error| HttpApiError::bad_request(error.to_string()))?
        .list_repositories()
        .await
        .map_err(|error| HttpApiError::bad_request(error.to_string()))
}

/// One name's copy on a machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Copy {
    None,
    Sent,
    /// Changed here after it was sent.
    Changed,
}

fn copy(here: &str, there: Option<&String>) -> Copy {
    match there {
        None => Copy::None,
        Some(revision) if revision == here => Copy::Sent,
        Some(_) => Copy::Changed,
    }
}

/// What is kept on one side of the names asked for: name → revision.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Revisions {
    accounts: HashMap<String, String>,
    environments: HashMap<String, String>,
}

async fn revisions(project: &str, accounts: &[String], environments: &[String]) -> Revisions {
    let store = store();
    let mut found = Revisions::default();
    for name in accounts.iter().take(MAX_NAMES) {
        if let Ok(Some(kept)) = test_accounts::load(store.as_ref(), project, name).await {
            found.accounts.insert(name.clone(), kept.revision);
        }
    }
    for name in environments.iter().take(MAX_NAMES) {
        if let Ok(Some(kept)) = test_environments::read(store.as_ref(), project, name).await {
            found.environments.insert(name.clone(), kept.revision);
        }
    }
    found
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LookInput {
    #[serde(flatten)]
    project: Project,
    #[serde(default)]
    accounts: Vec<String>,
    #[serde(default)]
    environments: Vec<String>,
}

/// The machines that have the project, and each name's copy there.
async fn look(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Json(input): Json<LookInput>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    let project = project_id(&backend, &input.project).await?;
    let here = repositories(&backend).await?;
    let mine = revisions(&project, &input.accounts, &input.environments).await;
    let mut kept = Vec::new();
    for name in input.accounts.iter().take(MAX_NAMES) {
        kept.push(test_accounts::summary(store().as_ref(), &project, name).await);
    }
    let question = json!({
        "act": "look", "project": project,
        "accounts": input.accounts, "environments": input.environments,
    });
    let with_it = lists()
        .all()
        .into_iter()
        .filter(|machine| shared(&here, &machine.list.repositories).contains(&project));
    let asked = with_it.map(|machine| {
        let (backend, question, mine, project) = (&backend, &question, &mine, &project);
        async move {
            let answer = match machine.reach {
                Reach::Online => {
                    machine_json(backend, &machine.machine, "POST", THERE, Some(question)).await
                }
                _ => Err(String::new()),
            };
            // Only a DCC older than this has no such route.
            let old = matches!(&answer, Err(error) if error.ends_with("answered 404"));
            let there = answer
                .ok()
                .and_then(|answer| serde_json::from_value::<Revisions>(answer).ok());
            let online = there.is_some() || old;
            // Away, what was sent is what this computer remembers.
            let there = match there {
                Some(there) => there,
                None => remembered(project, &machine.machine, mine).await,
            };
            let of = |mine: &HashMap<String, String>, there: &HashMap<String, String>| {
                mine.iter()
                    .map(|(name, revision)| (name.clone(), copy(revision, there.get(name))))
                    .collect::<HashMap<_, _>>()
            };
            json!({
                "id": machine.machine,
                "name": machine.name,
                "online": online,
                "old": old,
                "accounts": of(&mine.accounts, &there.accounts),
                "environments": of(&mine.environments, &there.environments),
            })
        }
    });
    let machines = futures::future::join_all(asked).await;
    Ok(Json(json!({ "accounts": kept, "machines": machines })))
}

async fn remembered(project: &str, machine: &str, mine: &Revisions) -> Revisions {
    let store = store();
    let is = |machines: &[String]| machines.iter().any(|one| one == machine);
    let mut found = Revisions::default();
    for (name, revision) in &mine.accounts {
        if let Ok(Some(kept)) = test_accounts::load(store.as_ref(), project, name).await {
            if is(&kept.machines) {
                found.accounts.insert(name.clone(), revision.clone());
            }
        }
    }
    for (name, revision) in &mine.environments {
        if let Ok(Some(kept)) = test_environments::read(store.as_ref(), project, name).await {
            if is(&kept.machines) {
                found.environments.insert(name.clone(), revision.clone());
            }
        }
    }
    found
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Act {
    Send,
    Remove,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActInput {
    #[serde(flatten)]
    project: Project,
    act: Act,
    kind: Kind,
    name: String,
}

/// "Enviar", "Atualizar" and "Remover de lá".
async fn act(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(machine): Path<String>,
    Json(input): Json<ActInput>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    let project = project_id(&backend, &input.project).await?;
    let done = match input.act {
        Act::Send => send(&backend, &machine, &project, input.kind, &input.name).await,
        Act::Remove => remove(&backend, &machine, &project, input.kind, &input.name).await,
    };
    done.map_err(HttpApiError::bad_request)?;
    Ok(Json(json!({ "ok": true })))
}

/// Remembers, or forgets, that the machine has a copy.
async fn mark(
    project: &str,
    machine: &str,
    kind: Kind,
    name: &str,
    has: bool,
) -> Result<(), String> {
    let store = store();
    let change = |machines: &mut Vec<String>| {
        machines.retain(|one| one != machine);
        if has {
            machines.push(machine.to_string());
        }
    };
    match kind {
        Kind::Account => {
            if let Some(mut kept) = test_accounts::load(store.as_ref(), project, name).await? {
                change(&mut kept.machines);
                test_accounts::put(store.as_ref(), project, name, &kept).await?;
            }
        }
        Kind::Environment => {
            if let Some(mut kept) = test_environments::read(store.as_ref(), project, name).await? {
                change(&mut kept.machines);
                test_environments::put(store.as_ref(), project, name, &kept).await?;
            }
        }
    }
    Ok(())
}

async fn send(
    backend: &HttpBackend,
    machine: &str,
    project: &str,
    kind: Kind,
    name: &str,
) -> Result<(), String> {
    let gone = || "this is no longer kept on this computer".to_string();
    let store = store();
    let value = match kind {
        Kind::Account => {
            let mut kept = test_accounts::load(store.as_ref(), project, name)
                .await?
                .ok_or_else(gone)?;
            kept.machines.clear();
            json!(kept)
        }
        Kind::Environment => {
            let mut kept = test_environments::read(store.as_ref(), project, name)
                .await?
                .ok_or_else(gone)?;
            kept.machines.clear();
            json!(kept)
        }
    };
    // Marked first: a send whose answer is lost may have arrived.
    mark(project, machine, kind, name, true).await?;
    let body = json!({
        "act": "keep", "project": project, "kind": kind, "name": name, "value": value,
    });
    machine_json(backend, machine, "POST", THERE, Some(&body))
        .await
        .map(|_| ())
}

async fn remove(
    backend: &HttpBackend,
    machine: &str,
    project: &str,
    kind: Kind,
    name: &str,
) -> Result<(), String> {
    let body = json!({ "act": "forget", "project": project, "kind": kind, "name": name });
    machine_json(backend, machine, "POST", THERE, Some(&body)).await?;
    mark(project, machine, kind, name, false).await
}

/// The machines a name was sent to, before it is renamed or deleted here.
pub(super) async fn sent_to(project: &str, kind: Kind, name: &str) -> Vec<String> {
    let store = store();
    match kind {
        Kind::Account => test_accounts::load(store.as_ref(), project, name)
            .await
            .ok()
            .flatten()
            .map(|kept| kept.machines),
        Kind::Environment => test_environments::read(store.as_ref(), project, name)
            .await
            .ok()
            .flatten()
            .map(|kept| kept.machines),
    }
    .unwrap_or_default()
}

/// It is gone here: gone there too. The names of the machines that did not
/// answer, which may still have it.
pub(super) async fn remove_from(
    backend: &HttpBackend,
    machines: Vec<String>,
    project: &str,
    kind: Kind,
    name: &str,
) -> Vec<String> {
    let mut left = Vec::new();
    for machine in machines {
        // One no longer paired cannot be asked.
        let Some((shown, _)) = lists().reach_of(&machine) else {
            continue;
        };
        if remove(backend, &machine, project, kind, name).await.is_err() {
            left.push(shown);
        }
    }
    left
}

#[derive(Deserialize)]
#[serde(tag = "act", rename_all = "snake_case")]
enum ThereInput {
    Look {
        project: String,
        #[serde(default)]
        accounts: Vec<String>,
        #[serde(default)]
        environments: Vec<String>,
    },
    Keep {
        project: String,
        kind: Kind,
        name: String,
        value: Value,
    },
    Forget {
        project: String,
        kind: Kind,
        name: String,
    },
}

/// The machine's side.
async fn there(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<ThereInput>,
) -> Result<Json<Value>, HttpApiError> {
    let store = store();
    match input {
        ThereInput::Look {
            project,
            accounts,
            environments,
        } => Ok(Json(json!(
            revisions(&project, &accounts, &environments).await
        ))),
        ThereInput::Keep {
            project,
            kind,
            name,
            value,
        } => {
            let known = repositories(&backend).await?;
            if name.trim().is_empty() || !known.iter().any(|one| one.project_id.0 == project) {
                return Err(HttpApiError::bad_request("this machine has no such project"));
            }
            // Never serde's own words: they may quote the value.
            let unread = |_| HttpApiError::bad_request("what was sent could not be read");
            match kind {
                Kind::Account => {
                    let sent: TestAccount = serde_json::from_value(value).map_err(unread)?;
                    test_accounts::receive(store.as_ref(), &project, &name, sent).await
                }
                Kind::Environment => {
                    let sent: KeptEnvironment = serde_json::from_value(value).map_err(unread)?;
                    test_environments::receive(store.as_ref(), &project, &name, sent).await
                }
            }
            .map_err(HttpApiError::bad_request)?;
            Ok(Json(json!({ "ok": true })))
        }
        ThereInput::Forget {
            project,
            kind,
            name,
        } => {
            match kind {
                Kind::Account => test_accounts::delete(store.as_ref(), &project, &name).await,
                Kind::Environment => {
                    test_environments::delete(store.as_ref(), &project, &name).await
                }
            }
            .map_err(HttpApiError::bad_request)?;
            Ok(Json(json!({ "ok": true })))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_of_before_a_change_is_told_from_the_same_one() {
        assert_eq!(copy("b", None), Copy::None);
        assert_eq!(copy("b", Some(&"b".to_string())), Copy::Sent);
        assert_eq!(copy("b", Some(&"a".to_string())), Copy::Changed);
        // Kept before revisions existed, on both sides.
        assert_eq!(copy("", Some(&String::new())), Copy::Sent);
    }

    #[tokio::test]
    async fn what_a_machine_says_it_has_carries_no_secret() {
        let store = store();
        let sent = TestAccount {
            login: "teste@loja.test".into(),
            password: "s3nha-de-teste".to_string().into(),
            sites: vec!["http://localhost:3000".into()],
            revision: "r-1".into(),
            ..Default::default()
        };
        test_accounts::receive(store.as_ref(), "p-carry", "Lojista", sent)
            .await
            .unwrap();
        let names = ["Lojista".to_string(), "Outra".to_string()];
        let said = json!(revisions("p-carry", &names, &[]).await).to_string();
        assert!(said.contains("r-1") && !said.contains("Outra"), "{said}");
        assert!(!said.contains("s3nha") && !said.contains("teste@"), "{said}");
        mark("p-carry", "m-1", Kind::Account, "Lojista", true).await.unwrap();
        mark("p-carry", "m-1", Kind::Account, "Lojista", true).await.unwrap();
        assert_eq!(sent_to("p-carry", Kind::Account, "Lojista").await, ["m-1"]);
        mark("p-carry", "m-1", Kind::Account, "Lojista", false).await.unwrap();
        assert!(sent_to("p-carry", Kind::Account, "Lojista").await.is_empty());
    }
}
