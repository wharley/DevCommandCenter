//! `GET /api/v1/mcp/own-client?definitionId=`: the OAuth app the person
//! registered themself for a connector (Slack's Client ID and Secret), so
//! signing in to the same connector on a paired machine does not ask for
//! them again. Only an app the person typed in comes out; a client DCC
//! registered on its own, and the sign-in's tokens, never do. Asked by this
//! computer's app only: the machine proxy refuses the path
//! (`remote_connector::path_allowed_for`).

use super::*;
use dcc_core::domain::mcp::McpDefinitionId;
use dcc_infra::credential_store::SystemCredentialStore;
use dcc_infra::mcp_db::SqliteMcpRepo;
use dcc_infra::mcp_oauth::{ClientRegistrationKind, McpOauthClient};
use dcc_tauri::mcp_connect::{load_credential, ConnectStores};

pub(crate) const PATH: &str = "/api/v1/mcp/own-client";

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route(PATH, get(own_client))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Which {
    definition_id: String,
}

async fn own_client(
    State(backend): State<Arc<HttpBackend>>,
    Query(which): Query<Which>,
) -> Result<Json<Value>, HttpApiError> {
    let repo = SqliteMcpRepo::open(&backend.workspace.db_path)
        .map_err(|error| HttpApiError::internal(error.to_string()))?;
    let stores = ConnectStores {
        repo: Arc::new(repo),
        credentials: Arc::new(SystemCredentialStore::default()),
    };
    let credential = load_credential(&stores, &McpDefinitionId(which.definition_id))
        .await
        .ok()
        .flatten();
    Ok(Json(answer(credential.map(|credential| credential.client))))
}

fn answer(client: Option<McpOauthClient>) -> Value {
    match client.filter(|client| client.registration == ClientRegistrationKind::UserProvided) {
        Some(client) => json!({
            "client": { "clientId": client.client_id, "clientSecret": client.client_secret }
        }),
        None => json!({ "client": null }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_infra::mcp_oauth::ClientAuthMethod;

    fn client(registration: ClientRegistrationKind) -> McpOauthClient {
        McpOauthClient {
            client_id: "123.456".into(),
            client_secret: Some("s".into()),
            auth_method: ClientAuthMethod::ClientSecretPost,
            registration,
            redirect_uri: "http://localhost:46327/oauth/mcp/callback".into(),
        }
    }

    #[test]
    fn only_an_app_the_person_typed_in_comes_out() {
        let typed = answer(Some(client(ClientRegistrationKind::UserProvided)));
        assert_eq!(typed["client"]["clientId"], "123.456");
        assert_eq!(typed["client"]["clientSecret"], "s");
        assert!(answer(Some(client(ClientRegistrationKind::Dynamic)))["client"].is_null());
        assert!(answer(Some(client(ClientRegistrationKind::MetadataDocument)))["client"].is_null());
        assert!(answer(None)["client"].is_null());
    }
}
