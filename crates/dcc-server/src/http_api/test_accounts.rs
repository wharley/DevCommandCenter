//! Skills › Testes › Conta: the person writes a project's test account on
//! this computer. What was written never comes back (`AccountSummary`), and
//! a paired phone does not reach these.
use super::test_secrets_carry::{remove_from, sent_to, Kind};
use super::*;
use axum::Extension;
use crate::http_auth::PairedDeviceIdentity;
use crate::test_account_store::store;
use dcc_core::domain::project_testing::{TestAddress, TestingChange};
use dcc_infra::test_accounts::{self, AccountEdit};

pub(super) type Phone = Option<Extension<PairedDeviceIdentity>>;

pub(super) fn only_here(phone: &Phone) -> Result<(), HttpApiError> {
    match phone {
        Some(_) => Err(HttpApiError::bad_request(
            "test accounts are written only on the computer that keeps them",
        )),
        None => Ok(()),
    }
}

pub(super) async fn project_of(backend: &HttpBackend, workspace_id: &str) -> Result<String, HttpApiError> {
    let repo = dcc_infra::db::SqliteWorkspaceRepo::open(backend.sessions.database_file())
        .map_err(|error| HttpApiError::bad_request(error.to_string()))?;
    let id = dcc_core::domain::workspace::WorkspaceId(workspace_id.to_string());
    dcc_core::ports::WorkspaceRepo::get_workspace(&repo, &id)
        .await
        .ok()
        .flatten()
        .map(|workspace| workspace.project_id.0)
        .ok_or_else(|| HttpApiError::not_found("this task is not known to DCC"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ListInput {
    workspace_id: String,
    names: Vec<String>,
}

pub(super) async fn list(
    State(backend): State<Arc<HttpBackend>>,
    phone: Phone,
    Json(input): Json<ListInput>,
) -> Result<Json<Value>, HttpApiError> {
    only_here(&phone)?;
    let project = project_of(&backend, &input.workspace_id).await?;
    let mut accounts = Vec::new();
    for name in input.names.iter().take(20) {
        accounts.push(test_accounts::summary(store().as_ref(), &project, name).await);
    }
    Ok(Json(json!({ "accounts": accounts })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SaveInput {
    checkout_root: String,
    workspace_id: String,
    previous: String,
    name: String,
    account: AccountEdit,
}

/// The account first, then its name in the project's file: a name with no
/// account is only a sign-in by hand, never the other way around.
pub(super) async fn save(
    State(backend): State<Arc<HttpBackend>>,
    phone: Phone,
    Json(input): Json<SaveInput>,
) -> Result<Json<Value>, HttpApiError> {
    only_here(&phone)?;
    let project = project_of(&backend, &input.workspace_id).await?;
    let known = {
        let root = input.checkout_root.clone();
        let testing = tokio::task::spawn_blocking(move || {
            dcc_infra::project_testing::load_testing(&root)
        })
        .await
        .map_err(|error| HttpApiError::bad_request(error.to_string()))?;
        // With no address of its own it signs in on the commit's deploys.
        let deploys = testing.environments.iter().any(|one| {
            !one.production && matches!(one.address, TestAddress::Deploy { .. })
        });
        if !deploys && input.account.sites.iter().all(|site| site.trim().is_empty()) {
            return Err(HttpApiError::bad_request("say where it may sign in"));
        }
        let mut after = testing.clone();
        after
            .apply(TestingChange::SaveAccount {
                previous: input.previous.clone(),
                name: input.name.clone(),
            })
            .map_err(HttpApiError::bad_request)?;
        after.accounts != testing.accounts
    };
    let renamed = input.previous.trim().to_lowercase() != input.name.trim().to_lowercase();
    let sent = if renamed && !input.previous.trim().is_empty() {
        sent_to(&project, Kind::Account, &input.previous).await
    } else {
        Vec::new()
    };
    test_accounts::save(
        store().as_ref(),
        &project,
        &input.previous,
        &input.name,
        &input.account,
    )
    .await
    .map_err(HttpApiError::bad_request)?;
    if known {
        let change = TestingChange::SaveAccount {
            previous: input.previous.clone(),
            name: input.name.clone(),
        };
        project_rules::write_testing(&backend, input.workspace_id.clone(), &input.checkout_root, change).await?;
    }
    let left = remove_from(&backend, sent, &project, Kind::Account, &input.previous).await;
    Ok(Json(json!({ "ok": true, "left": left })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TakeOverInput {
    session_id: String,
}

/// "Assumir", on the Browser's strip.
/// The person may be at a paired computer, over a machine's page; a phone
/// never gets here (`remote_connector::path_allowed_for`).
pub(super) async fn take_over(
    Json(input): Json<TakeOverInput>,
) -> Result<Json<Value>, HttpApiError> {
    let runs = crate::test_runs::test_runs();
    if let Some(live) = runs.in_session(&input.session_id) {
        runs.change(&live.run.id, |live| live.taken_over = true);
        if let Some(recording) = &live.recording {
            recording.hold(true);
        }
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DeleteInput {
    checkout_root: String,
    workspace_id: String,
    name: String,
}

pub(super) async fn delete(
    State(backend): State<Arc<HttpBackend>>,
    phone: Phone,
    Json(input): Json<DeleteInput>,
) -> Result<Json<Value>, HttpApiError> {
    only_here(&phone)?;
    let project = project_of(&backend, &input.workspace_id).await?;
    let sent = sent_to(&project, Kind::Account, &input.name).await;
    test_accounts::delete(store().as_ref(), &project, &input.name)
        .await
        .map_err(HttpApiError::bad_request)?;
    let left = remove_from(&backend, sent, &project, Kind::Account, &input.name).await;
    let change = TestingChange::DeleteAccount { name: input.name };
    project_rules::write_testing(&backend, input.workspace_id, &input.checkout_root, change).await?;
    Ok(Json(json!({ "ok": true, "left": left })))
}
