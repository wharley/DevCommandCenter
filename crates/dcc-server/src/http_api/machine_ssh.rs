//! A machine's SSH route and a task's ports through it
//! (`crate::machine_ssh`, `crate::machine_ports`), for the app on this
//! computer only:
//! - `GET /api/v1/machines/:id/ssh` → `{address}` (null without one);
//! - `PUT` `{address: "user@host[:port]"}` checks DCC's key gets in, then
//!   keeps it; `DELETE` forgets it;
//! - `POST /api/v1/machines/:id/ports/forward` `{port}` → `{localPort}`.
use std::time::Duration;

use super::machine_tasks::operator;
use super::*;
use crate::machine_ssh::{self, SshRoute};
use crate::server_install::ssh::{self, Auth};

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route(
            "/api/v1/machines/:id/ssh",
            get(read).put(write).delete(forget),
        )
        .route("/api/v1/machines/:id/ports/forward", post(forward))
}

async fn read(
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    let route = machine_ssh::route(&ssh::ssh_dir(), &id);
    Ok(Json(
        json!({ "address": route.as_ref().map(SshRoute::address) }),
    ))
}

/// "user@host" or "user@host:port".
fn parse_address(address: &str) -> Option<(String, String, Option<u16>)> {
    let (user, rest) = address.trim().split_once('@')?;
    let (host, port) = match rest.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') => (host, Some(port.parse().ok()?)),
        _ => (rest, None),
    };
    let plain = |value: &str| {
        !value.is_empty()
            && !value.starts_with('-')
            && value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    };
    (plain(user) && plain(host)).then(|| (user.to_string(), host.to_string(), port))
}

#[derive(Deserialize)]
struct WriteInput {
    address: String,
}

async fn write(
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
    Json(input): Json<WriteInput>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    let (user, host, port) = parse_address(&input.address)
        .ok_or_else(|| HttpApiError::BadRequest("use usuário@endereço".into()))?;
    let dir = ssh::ssh_dir();
    let target = ssh::resolve(&host, port, Some(&user))
        .await
        .map_err(|error| HttpApiError::BadRequest(error.to_string()))?;
    // DCC's key, the kept host key: what a tunnel will use.
    ssh::run(&dir, &target, &Auth::Keys, "true", Duration::from_secs(20))
        .await
        .map_err(|error| HttpApiError::BadGateway(error.to_string()))?;
    let route = SshRoute::of(&target);
    machine_ssh::save(&dir, &id, route.clone())
        .map_err(|error| HttpApiError::internal(error.to_string()))?;
    crate::machine_ports::close_all(&id);
    crate::machine_direct::forget(&id);
    Ok(Json(json!({ "address": route.address() })))
}

async fn forget(
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    machine_ssh::forget(&ssh::ssh_dir(), &id)
        .map_err(|error| HttpApiError::internal(error.to_string()))?;
    crate::machine_ports::close_all(&id);
    crate::machine_direct::forget(&id);
    Ok(Json(json!({ "address": null })))
}

#[derive(Deserialize)]
struct ForwardInput {
    port: u16,
}

async fn forward(
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
    Json(input): Json<ForwardInput>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    let dir = ssh::ssh_dir();
    let route = machine_ssh::route(&dir, &id).ok_or_else(|| {
        HttpApiError::Refused(
            "no_ssh_route",
            "Para abrir as portas da tarefa aqui, diga o endereço SSH da máquina em Máquinas."
                .into(),
            Value::Null,
        )
    })?;
    let local = crate::machine_ports::forward(&dir, &id, &route, input.port)
        .await
        .map_err(HttpApiError::BadGateway)?;
    Ok(Json(json!({ "localPort": local })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_a_user_a_host_and_maybe_a_port() {
        assert_eq!(
            parse_address("dcc@189.24.2.232"),
            Some(("dcc".into(), "189.24.2.232".into(), None))
        );
        assert_eq!(
            parse_address(" dcc@vps.example.com:2222 "),
            Some(("dcc".into(), "vps.example.com".into(), Some(2222)))
        );
        assert_eq!(parse_address("189.24.2.232"), None);
        assert_eq!(parse_address("dcc@-oProxyCommand=x"), None);
        assert_eq!(parse_address("dcc@host:abc"), None);
    }
}
