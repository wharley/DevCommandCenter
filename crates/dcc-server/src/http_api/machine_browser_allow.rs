//! "Liberar" on "Navegador das tarefas" (`server_install::browser_sandbox`),
//! for the app here only: `POST /api/v1/machines/:id/browser/allow`
//! `{user?, password?}` enters the machine as its administrator (`root`
//! unless told, with this Mac's keys unless a password is given) once, and
//! writes the profile for the user DCC runs as there. Answers `{state:
//! "allowed" | "notNeeded"}`; `admin_denied` (409) when the machine refused
//! that login, so the app asks for the password; the password is never kept.
use std::time::Duration;

use super::machine_tasks::operator;
use super::*;
use crate::machine_ssh::SshRoute;
use crate::server_install::browser_sandbox;
use crate::server_install::scripts;
use crate::server_install::ssh::{self, Auth, SshError, Target};

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/machines/:id/browser/allow", post(allow))
}

const NO_ROUTE: &str =
    "Para liberar o navegador daqui, diga o endereço SSH da máquina em Portas das tarefas.";

#[derive(Deserialize, Default)]
struct AllowInput {
    #[serde(default)]
    user: Option<String>,
    #[serde(default)]
    password: Option<String>,
}

/// The same machine as the route, entered as `admin`; an alias keeps its
/// own settings (`-l` wins over its `User`), a typed `user@host` does not
/// carry its user.
fn admin_target(route: &SshRoute, admin: &str) -> Target {
    let input = if route.input.contains('@') {
        route.host.clone()
    } else {
        route.input.clone()
    };
    Target {
        input,
        host: route.host.clone(),
        port: route.port,
        user: admin.to_string(),
    }
}

/// A login name only: never something the shell or `ssh` would read as more.
fn admin_of(input: Option<String>) -> Result<String, HttpApiError> {
    let user = input
        .map(|user| user.trim().to_string())
        .filter(|user| !user.is_empty())
        .unwrap_or_else(|| "root".to_string());
    let plain = !user.starts_with('-')
        && user
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    plain
        .then_some(user)
        .ok_or_else(|| HttpApiError::BadRequest("unexpected user".into()))
}

async fn allow(
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
    input: Option<Json<AllowInput>>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    let input = input.map(|Json(input)| input).unwrap_or_default();
    let admin = admin_of(input.user)?;
    let dir = ssh::ssh_dir();
    let route = crate::machine_ssh::route(&dir, &id)
        .ok_or_else(|| HttpApiError::Refused("no_ssh_route", NO_ROUTE.into(), Value::Null))?;
    let auth = match input.password.filter(|secret| !secret.is_empty()) {
        Some(secret) => Auth::Password(secret),
        None => Auth::Keys,
    };
    let script = browser_sandbox::allow(&route.user);
    let ran = ssh::run(
        &dir,
        &admin_target(&route, &admin),
        &auth,
        &script,
        Duration::from_secs(60),
    )
    .await
    .map_err(|error| match error {
        SshError::Denied => HttpApiError::Refused(
            "admin_denied",
            format!("A máquina não aceitou entrar como {admin} com essa senha ou chave."),
            Value::Null,
        ),
        other => HttpApiError::BadGateway(other.to_string()),
    })?;
    let (values, done) = scripts::read(&ran.stdout);
    if !done {
        let code = scripts::value(&values, "error").unwrap_or("");
        return Err(HttpApiError::Refused(
            "not_allowed",
            browser_sandbox::reason(code).to_string(),
            json!({ "details": format!("{}\n{}", ran.stdout.trim(), ran.stderr.trim()).trim() }),
        ));
    }
    let state = if scripts::value(&values, "needed") == Some("0") {
        "notNeeded"
    } else {
        "allowed"
    };
    Ok(Json(json!({ "state": state })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(input: &str) -> SshRoute {
        SshRoute {
            input: input.into(),
            host: "203.0.113.7".into(),
            port: 2222,
            user: "dcc".into(),
        }
    }

    #[test]
    fn the_administrator_enters_the_same_machine_by_its_own_name() {
        let typed = admin_target(&route("dcc@203.0.113.7"), "root");
        assert_eq!(
            (typed.input.as_str(), typed.port, typed.user.as_str()),
            ("203.0.113.7", 2222, "root")
        );
        let alias = admin_target(&route("vps"), "root");
        assert_eq!(alias.input, "vps");
    }

    #[test]
    fn only_a_login_name_is_taken() {
        assert_eq!(admin_of(None).unwrap(), "root");
        assert_eq!(admin_of(Some(" ubuntu ".into())).unwrap(), "ubuntu");
        assert!(admin_of(Some("-oProxyCommand=x".into())).is_err());
        assert!(admin_of(Some("root; rm -rf /".into())).is_err());
    }
}
