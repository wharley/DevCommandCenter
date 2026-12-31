//! Skills › Testes › Ambiente: what the person decides of one beside the
//! project's file (`dcc_infra::test_environments`), on this computer. The
//! header never comes back, and a paired phone does not reach these.
use super::test_accounts::{only_here, project_of, Phone};
use super::test_secrets_carry::{remove_from, sent_to, Kind};
use super::*;
use crate::test_account_store::store;
use dcc_core::domain::project_testing::{TestEnvironment, TestingChange};
use dcc_infra::test_environments::{self, split_header, EnvironmentEdit};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ListInput {
    workspace_id: String,
    environments: Vec<TestEnvironment>,
}

pub(super) async fn list(
    State(backend): State<Arc<HttpBackend>>,
    phone: Phone,
    Json(input): Json<ListInput>,
) -> Result<Json<Value>, HttpApiError> {
    only_here(&phone)?;
    let project = project_of(&backend, &input.workspace_id).await?;
    let mut environments = Vec::new();
    for environment in input.environments.iter().take(20) {
        environments
            .push(test_environments::summary(store().as_ref(), &project, environment).await);
    }
    Ok(Json(json!({ "environments": environments })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SaveInput {
    checkout_root: String,
    workspace_id: String,
    previous: String,
    environment: TestEnvironment,
    kept: EnvironmentEdit,
}

/// The file first: with nothing kept for it, an environment only asks more.
pub(super) async fn save(
    State(backend): State<Arc<HttpBackend>>,
    phone: Phone,
    Json(input): Json<SaveInput>,
) -> Result<Json<Value>, HttpApiError> {
    only_here(&phone)?;
    let project = project_of(&backend, &input.workspace_id).await?;
    let header = input.kept.header.trim();
    if !header.is_empty() && split_header(header).is_none() {
        return Err(HttpApiError::bad_request("write the header as name: value"));
    }
    let change = TestingChange::SaveEnvironment {
        previous: input.previous.clone(),
        environment: input.environment.clone(),
    };
    project_rules::write_testing(&backend, input.workspace_id, &input.checkout_root, change)
        .await?;
    let before = match input.previous.trim() {
        "" => input.environment.name.clone(),
        previous => previous.to_string(),
    };
    let sent = sent_to(&project, Kind::Environment, &before).await;
    test_environments::save(
        store().as_ref(),
        &project,
        &input.previous,
        &input.environment,
        &input.kept,
    )
    .await
    .map_err(HttpApiError::bad_request)?;
    // Renamed, or with nothing kept of it any more: gone from there too.
    let still = sent_to(&project, Kind::Environment, &before).await;
    let gone = sent.into_iter().filter(|one| !still.contains(one)).collect();
    let left = remove_from(&backend, gone, &project, Kind::Environment, &before).await;
    Ok(Json(json!({ "ok": true, "left": left })))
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
    let sent = sent_to(&project, Kind::Environment, &input.name).await;
    test_environments::delete(store().as_ref(), &project, &input.name)
        .await
        .map_err(HttpApiError::bad_request)?;
    let left = remove_from(&backend, sent, &project, Kind::Environment, &input.name).await;
    let change = TestingChange::DeleteEnvironment { name: input.name };
    project_rules::write_testing(&backend, input.workspace_id, &input.checkout_root, change)
        .await?;
    Ok(Json(json!({ "ok": true, "left": left })))
}
