//! DCC on a machine this Mac reaches by SSH (`server_install::upkeep`),
//! for the app here only:
//! - `GET /api/v1/machines/:id/slots` → `{current, previous}` (both null
//!   without an SSH route);
//! - `POST …/update` `{version?}` → `{version}`: this app's version unless
//!   told, the release's latest when that one was never published;
//! - `POST …/rollback` → `{version}`;
//! - `POST …/uninstall` → DCC leaves the machine, and the machine leaves
//!   this computer.
use std::time::Duration;

use super::machine_tasks::operator;
use super::*;
use crate::server_install::scripts;
use crate::server_install::ssh::{self, Auth};
use crate::server_install::upkeep;

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/machines/:id/slots", get(slots))
        .route("/api/v1/machines/:id/update", post(update))
        .route("/api/v1/machines/:id/rollback", post(rollback))
        .route("/api/v1/machines/:id/uninstall", post(uninstall))
}

const NO_ROUTE: &str =
    "Para cuidar do DCC da máquina daqui, diga o endereço SSH dela em Portas das tarefas.";

/// Runs `script` on the machine; its `key=value` lines when it finished.
async fn run(
    id: &str,
    script: &str,
    limit: Duration,
) -> Result<Vec<(String, String)>, HttpApiError> {
    let dir = ssh::ssh_dir();
    let route = crate::machine_ssh::route(&dir, id)
        .ok_or_else(|| HttpApiError::Refused("no_ssh_route", NO_ROUTE.into(), Value::Null))?;
    let ran = ssh::run(&dir, &route.target(), &Auth::Keys, script, limit)
        .await
        .map_err(|error| HttpApiError::BadGateway(error.to_string()))?;
    let (values, done) = scripts::read(&ran.stdout);
    if done {
        return Ok(values);
    }
    let why = match scripts::value(&values, "error") {
        Some("rolled-back") => {
            "A versão nova não respondeu: a máquina voltou para a anterior, com os dados de antes."
                .to_string()
        }
        Some("no-previous") => "Não há uma versão anterior guardada na máquina.".to_string(),
        Some("unsupported") => "Só máquinas Linux com systemd são cuidadas daqui.".to_string(),
        Some("checksum") => "O pacote baixado não confere com a release.".to_string(),
        Some(other) => format!("a máquina parou com {other}"),
        None => format!("{} {}", ran.stdout.trim(), ran.stderr.trim())
            .trim()
            .to_string(),
    };
    Err(HttpApiError::BadGateway(why))
}

async fn slots(
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    if crate::machine_ssh::route(&ssh::ssh_dir(), &id).is_none() {
        return Ok(Json(json!({ "current": null, "previous": null })));
    }
    let values = run(&id, &upkeep::slots(), Duration::from_secs(20)).await?;
    let read = |key| scripts::value(&values, key).filter(|value| !value.is_empty());
    Ok(Json(
        json!({ "current": read("current"), "previous": read("previous") }),
    ))
}

#[derive(Deserialize, Default)]
struct UpdateInput {
    #[serde(default)]
    version: Option<String>,
}

fn version_of(input: Option<String>) -> Result<String, HttpApiError> {
    let version = input.unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
    let plain = !version.is_empty()
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
    plain
        .then_some(version)
        .ok_or_else(|| HttpApiError::BadRequest("unexpected version".into()))
}

async fn update(
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
    input: Option<Json<UpdateInput>>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    let version = version_of(input.and_then(|Json(input)| input.version))?;
    let values = run(&id, &upkeep::update(&version), Duration::from_secs(15 * 60)).await?;
    // Its API answers on a new process: the next call opens the channel
    // and the tunnel again.
    crate::machine_direct::forget(&id);
    Ok(Json(
        json!({ "version": scripts::value(&values, "version") }),
    ))
}

async fn rollback(
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    let values = run(&id, &upkeep::rollback(), Duration::from_secs(3 * 60)).await?;
    crate::machine_direct::forget(&id);
    Ok(Json(
        json!({ "version": scripts::value(&values, "version") }),
    ))
}

async fn uninstall(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    run(&id, &upkeep::uninstall(), Duration::from_secs(60)).await?;
    super::machines::forget_machine(&backend, &id).await?;
    Ok(Json(json!({ "uninstalled": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_is_this_apps_unless_told_and_never_a_command() {
        assert_eq!(version_of(None).unwrap(), env!("CARGO_PKG_VERSION"));
        assert_eq!(version_of(Some("0.3.26".into())).unwrap(), "0.3.26");
        assert!(version_of(Some("0.3.26; rm -rf ~".into())).is_err());
        assert!(version_of(Some(String::new())).is_err());
    }
}
