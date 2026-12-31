//! What a machine's tests sign in with, sent by the person from this
//! computer (`docs/mockups/testar-na-vps-e-no-celular.html`, 1, local): a
//! test account, or what they decided of an environment. Nothing goes by
//! itself. It is read when it goes, over the encrypted channel, and the
//! machine keeps it in a file only DCC's user reads (`credential_store`).
//!
//! `POST /api/v1/machine/test-secrets` is the machine's side, for a paired
//! computer and never a phone (`remote_connector::path_allowed_for`); it
//! says which it has and of which revision, and no secret ever comes back.
//!
//! A project goes by its remote (`remote_key`), never by its id: the same
//! repository cloned on two computers has an id of its own on each.

use std::collections::HashMap;

use dcc_core::domain::repository::{remote_key, Repository};
use dcc_core::ports::RepositoryRepo;
use dcc_infra::db::SqliteWorkspaceRepo;
use dcc_infra::test_accounts::{self, TestAccount};
use dcc_infra::test_environments::{self, KeptEnvironment};

use super::machine_lists::{lists, Reach};
use super::machine_tasks::{machine_json, operator};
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
) -> Result<Vec<Repository>, HttpApiError> {
    SqliteWorkspaceRepo::open(backend.sessions.database_file())
        .map_err(|error| HttpApiError::bad_request(error.to_string()))?
        .list_repositories()
        .await
        .map_err(|error| HttpApiError::bad_request(error.to_string()))
}

fn key_of(repository: &Repository) -> Option<String> {
    repository.remote_url.as_deref().and_then(remote_key)
}

/// The project as every computer knows it; none without a remote.
fn key_in(repositories: &[Repository], project: &str) -> Option<String> {
    repositories
        .iter()
        .filter(|one| one.project_id.0 == project)
        .find_map(key_of)
}

/// This computer's own ids of that repository: one for each clone.
fn projects_of(repositories: &[Repository], key: &str) -> Vec<String> {
    let mut found: Vec<String> = repositories
        .iter()
        .filter(|one| key_of(one).as_deref() == Some(key))
        .map(|one| one.project_id.0.clone())
        .collect();
    found.sort();
    found.dedup();
    found
}

async fn key_here(backend: &HttpBackend, project: &str) -> Result<String, String> {
    let here = repositories(backend)
        .await
        .map_err(|_| "this computer's projects could not be read".to_string())?;
    key_in(&here, project).ok_or_else(|| "this project has no remote repository".to_string())
}

/// What all the clones have. One missing it, or with another, makes the
/// copy an old one: sending it again puts them right.
fn together(clones: Vec<Revisions>) -> Revisions {
    let all = clones.len();
    let join = |maps: Vec<HashMap<String, String>>| {
        let mut found: HashMap<String, Vec<String>> = HashMap::new();
        for (name, revision) in maps.into_iter().flatten() {
            found.entry(name).or_default().push(revision);
        }
        found
            .into_iter()
            .map(|(name, revisions)| {
                let same = revisions.len() == all && revisions.iter().all(|one| *one == revisions[0]);
                let revision = if same { revisions[0].clone() } else { "mixed".into() };
                (name, revision)
            })
            .collect()
    };
    let (accounts, environments) = clones
        .into_iter()
        .map(|one| (one.accounts, one.environments))
        .unzip();
    Revisions {
        accounts: join(accounts),
        environments: join(environments),
    }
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
    let key = key_in(&here, &project);
    let question = json!({
        "act": "look", "project": key,
        "accounts": input.accounts, "environments": input.environments,
    });
    let with_it = lists()
        .all()
        .into_iter()
        .filter(|machine| {
            key.as_ref()
                .is_some_and(|key| !projects_of(&machine.list.repositories, key).is_empty())
        });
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
    let key = key_here(backend, project).await?;
    // Marked first: a send whose answer is lost may have arrived.
    mark(project, machine, kind, name, true).await?;
    let body = json!({
        "act": "keep", "project": key, "kind": kind, "name": name, "value": value,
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
    let key = key_here(backend, project).await?;
    let body = json!({ "act": "forget", "project": key, "kind": kind, "name": name });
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
    let known = repositories(&backend).await?;
    match input {
        ThereInput::Look {
            project,
            accounts,
            environments,
        } => {
            let mut clones = Vec::new();
            for id in projects_of(&known, &project) {
                clones.push(revisions(&id, &accounts, &environments).await);
            }
            Ok(Json(json!(together(clones))))
        }
        ThereInput::Keep {
            project,
            kind,
            name,
            value,
        } => {
            let projects = projects_of(&known, &project);
            if name.trim().is_empty() || projects.is_empty() {
                return Err(HttpApiError::bad_request("this machine has no such project"));
            }
            // Never serde's own words: they may quote the value.
            let unread = |_| HttpApiError::bad_request("what was sent could not be read");
            match kind {
                Kind::Account => {
                    let sent: TestAccount = serde_json::from_value(value).map_err(unread)?;
                    for id in &projects {
                        test_accounts::receive(store.as_ref(), id, &name, sent.clone())
                            .await
                            .map_err(HttpApiError::bad_request)?;
                    }
                }
                Kind::Environment => {
                    let sent: KeptEnvironment = serde_json::from_value(value).map_err(unread)?;
                    for id in &projects {
                        test_environments::receive(store.as_ref(), id, &name, sent.clone())
                            .await
                            .map_err(HttpApiError::bad_request)?;
                    }
                }
            }
            Ok(Json(json!({ "ok": true })))
        }
        ThereInput::Forget {
            project,
            kind,
            name,
        } => {
            for id in projects_of(&known, &project) {
                match kind {
                    Kind::Account => test_accounts::delete(store.as_ref(), &id, &name).await,
                    Kind::Environment => {
                        test_environments::delete(store.as_ref(), &id, &name).await
                    }
                }
                .map_err(HttpApiError::bad_request)?;
            }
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

    #[test]
    fn a_project_is_the_same_wherever_it_was_cloned() {
        let clone = |id: &str, remote: Option<&str>| -> Repository {
            serde_json::from_value(json!({
                "id": format!("/{id}"), "projectId": id, "name": id, "rootPath": format!("/{id}"),
                "baseBranch": "main", "remoteUrl": remote, "createdAt": "", "updatedAt": "",
            }))
            .unwrap()
        };
        let here = [clone("mac", Some("git@github.com:Loja/App.git"))];
        let there = [
            clone("vps-1", Some("https://github.com/loja/app")),
            clone("vps-2", Some("https://github.com/loja/app.git")),
            clone("other", Some("https://github.com/loja/outro.git")),
            clone("folder", None),
        ];
        let key = key_in(&here, "mac").unwrap();
        assert_eq!(projects_of(&there, &key), ["vps-1", "vps-2"]);
        assert_eq!(key_in(&there, "folder"), None, "no remote is no other's");
    }

    #[test]
    fn a_clone_without_the_copy_makes_it_an_old_one() {
        let with = |revision: &str| Revisions {
            accounts: HashMap::from([("Lojista".to_string(), revision.to_string())]),
            ..Default::default()
        };
        let read = |clones| together(clones).accounts.get("Lojista").cloned();
        assert_eq!(read(vec![with("a"), with("a")]).as_deref(), Some("a"));
        for clones in [vec![with("a"), with("b")], vec![with("a"), Revisions::default()]] {
            assert_eq!(copy("a", read(clones).as_ref()), Copy::Changed);
        }
        assert_eq!(read(vec![Revisions::default()]), None);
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
