//! The project rules' writes from the native app (Skills › Regras): save or
//! delete one, each followed by the block in every agent's instruction file,
//! in the workspace's mutation queue like the skills (so they never land in
//! the middle of an agent's edit).
use super::*;
use dcc_core::domain::project_rules::ProjectRule;
use dcc_core::domain::project_testing::TestingChange;
use dcc_core::domain::workspace::WorkspaceId;
use dcc_infra::project_rules;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SaveInput {
    checkout_root: String,
    workspace_id: String,
    rule: ProjectRule,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DeleteInput {
    checkout_root: String,
    workspace_id: String,
    name: String,
}

/// Runs `write` on the authorised checkout in the workspace's queue.
async fn mutate<T: Send + 'static>(
    backend: &HttpBackend,
    workspace_id: String,
    root: &str,
    write: impl FnOnce(&str) -> Result<T, String> + Send + 'static,
) -> Result<T, HttpApiError> {
    let done = backend
        .workspace
        .run_registered_workspace_mutation_for_workspace_id(
            &WorkspaceId(workspace_id),
            root,
            move |authorized| {
                let authorized = authorized
                    .to_str()
                    .ok_or_else(|| "workspace path encoding is unsupported".to_string())?;
                write(authorized)
            },
        )
        .await
        .map_err(HttpApiError::bad_request)?;
    done.map_err(HttpApiError::bad_request)
}

pub(super) async fn save(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<SaveInput>,
) -> Result<Json<Value>, HttpApiError> {
    let rule = input.rule;
    let name = mutate(
        &backend,
        input.workspace_id,
        &input.checkout_root,
        move |root| {
            let name = project_rules::save_rule(root, rule)?;
            project_rules::compile_rules(root)?;
            Ok(name)
        },
    )
    .await?;
    Ok(Json(json!({ "ok": true, "name": name })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TestingInput {
    checkout_root: String,
    workspace_id: String,
    change: TestingChange,
}

/// Skills › Testes: one change to how the project is tested, then the
/// agents' files, which mention it beside the rules.
pub(super) async fn testing(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<TestingInput>,
) -> Result<Json<Value>, HttpApiError> {
    write_testing(&backend, input.workspace_id, &input.checkout_root, input.change).await?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn write_testing(
    backend: &HttpBackend,
    workspace_id: String,
    root: &str,
    change: TestingChange,
) -> Result<(), HttpApiError> {
    mutate(backend, workspace_id, root, move |root| {
        dcc_infra::project_testing::change_testing(root, change)?;
        project_rules::compile_rules(root)
    })
    .await
}

pub(super) async fn delete(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<DeleteInput>,
) -> Result<Json<Value>, HttpApiError> {
    let name = input.name;
    mutate(
        &backend,
        input.workspace_id,
        &input.checkout_root,
        move |root| {
            project_rules::delete_rule(root, &name)?;
            project_rules::compile_rules(root)
        },
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}
