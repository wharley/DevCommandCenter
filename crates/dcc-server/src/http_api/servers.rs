//! Adding a server from the Máquinas page (`crate::server_install`): the
//! `~/.ssh/config` names to suggest, checking the machine's key before
//! anything ("É esta a máquina?"), keeping it once the person trusts it,
//! and the install-then-pair job whose steps the card shows. The password
//! comes in once over this loopback API and is never kept. For the
//! operator on this computer only, like `/api/v1/machines`.
use super::*;
use crate::server_install::host_key::Trust;
use crate::server_install::ssh::{self, Auth, SshError, Target};
use crate::server_install::{jobs, ssh_config};

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/servers/ssh-hosts", get(ssh_hosts))
        .route("/api/v1/servers/check", post(check))
        .route("/api/v1/servers/trust", post(trust))
        .route("/api/v1/servers", post(add))
        .route("/api/v1/servers/jobs", get(running))
        .route("/api/v1/servers/jobs/:id", get(job))
        .route("/api/v1/servers/jobs/:id/stop", post(stop))
        .route("/api/v1/servers/jobs/:id/pair", post(pair_again))
}

fn operator(device: &Option<axum::Extension<PairedDeviceIdentity>>) -> Result<(), HttpApiError> {
    if device.is_some() {
        return Err(HttpApiError::Forbidden(
            "paired devices cannot add servers".into(),
        ));
    }
    Ok(())
}

/// What the form sent to find the machine.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Address {
    /// `189.24.2.232`, `root@189.24.2.232` or an alias of `~/.ssh/config`.
    address: String,
    #[serde(default)]
    port: Option<u16>,
    #[serde(default)]
    user: Option<String>,
}

impl Address {
    /// A user typed in the address wins over the field.
    async fn target(&self) -> Result<Target, HttpApiError> {
        let typed = self.address.trim();
        let (user, input) = match typed.split_once('@') {
            Some((user, host)) => (Some(user.to_string()), host),
            None => (self.user.clone(), typed),
        };
        if input.is_empty() {
            return Err(HttpApiError::bad_request("falta o endereço"));
        }
        ssh::resolve(input, self.port, user.as_deref())
            .await
            .map_err(|error| HttpApiError::bad_request(error.to_string()))
    }
}

fn unreachable(error: SshError) -> HttpApiError {
    match error {
        SshError::Failed(why) => HttpApiError::internal(why),
        other => HttpApiError::BadGateway(other.to_string()),
    }
}

fn target_json(target: &Target) -> Value {
    json!({ "host": target.host, "port": target.port, "user": target.user })
}

async fn ssh_hosts(
    device: Option<axum::Extension<PairedDeviceIdentity>>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    Ok(Json(json!({ "hosts": ssh_config::hosts().await })))
}

/// The machine's key against the kept ones, without logging in.
async fn check(
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Json(input): Json<Address>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    let target = input.target().await?;
    let offered = ssh::scan(&target).await.map_err(unreachable)?;
    let trust = match ssh::trust_state(&ssh::ssh_dir(), &target, &offered) {
        Some(Trust::Known) => json!({ "state": "known" }),
        Some(Trust::Unknown(key)) => {
            json!({ "state": "unknown", "kind": key.kind, "fingerprint": key.fingerprint })
        }
        Some(Trust::Changed { before, now }) => json!({
            "state": "changed", "kind": now.kind, "before": before, "fingerprint": now.fingerprint,
        }),
        None => {
            return Err(HttpApiError::BadGateway(
                "a máquina não ofereceu uma chave".into(),
            ))
        }
    };
    Ok(Json(
        json!({ "target": target_json(&target), "trust": trust }),
    ))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrustInput {
    #[serde(flatten)]
    address: Address,
    /// The fingerprint the person saw: only that key is kept.
    fingerprint: String,
}

async fn trust(
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Json(input): Json<TrustInput>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    let target = input.address.target().await?;
    let offered = ssh::scan(&target).await.map_err(unreachable)?;
    let key = offered
        .iter()
        .find(|key| key.fingerprint == input.fingerprint)
        .ok_or_else(|| {
            HttpApiError::Conflict(
                "a máquina não oferece mais essa chave; confira de novo".into(),
                Value::Null,
            )
        })?;
    ssh::trust(&ssh::ssh_dir(), &target, key)
        .map_err(|error| HttpApiError::internal(error.to_string()))?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddInput {
    #[serde(flatten)]
    address: Address,
    #[serde(default)]
    name: Option<String>,
    /// Used once to put DCC's key there; none means "usar minha chave SSH".
    #[serde(default)]
    password: Option<String>,
}

async fn add(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Json(input): Json<AddInput>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    let target = input.address.target().await?;
    let dir = ssh::ssh_dir();
    let offered = ssh::scan(&target).await.map_err(unreachable)?;
    if !matches!(
        ssh::trust_state(&dir, &target, &offered),
        Some(Trust::Known)
    ) {
        return Err(HttpApiError::Conflict(
            "confirme a impressão digital da máquina antes".into(),
            Value::Null,
        ));
    }
    let auth = match input.password.filter(|password| !password.is_empty()) {
        Some(password) => Auth::Password(password),
        None => Auth::Keys,
    };
    let name = input
        .name
        .map(|name| name.trim().chars().take(80).collect::<String>())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| target.host.clone());
    let id = jobs::start(
        backend.machines(),
        dir,
        target,
        auth,
        name,
        env!("CARGO_PKG_VERSION").to_string(),
    );
    Ok(Json(json!({ "job": jobs::view(&id) })))
}

async fn running(
    device: Option<axum::Extension<PairedDeviceIdentity>>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    Ok(Json(json!({ "jobs": jobs::running() })))
}

async fn job(
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    let job =
        jobs::view(&id).ok_or_else(|| HttpApiError::not_found("não achei esse passo a passo"))?;
    Ok(Json(json!({ "job": job })))
}

async fn stop(
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    Ok(Json(json!({ "stopped": jobs::stop(&id) })))
}

async fn pair_again(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    if !jobs::retry_pair(backend.machines(), ssh::ssh_dir(), &id) {
        return Err(HttpApiError::not_found(
            "essa máquina não terminou de instalar",
        ));
    }
    Ok(Json(json!({ "job": jobs::view(&id) })))
}
