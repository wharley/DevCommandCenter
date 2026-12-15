//! The steps of adding a server, in order, each reported as it starts and
//! ends (the mockup's steps card): probe, user, engine, service. Nothing is
//! changed before the probe passes, so a blocked machine is left as it was
//! ("Nada foi mudado na máquina"). The host key must already be trusted
//! (`ssh::trust_state` is `Known`): that question is the person's.

use std::path::Path;
use std::time::Duration;

use super::probe::{self, Probe, Problem};
use super::scripts;
use super::ssh::{self, Auth, SshError, Target};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Logging in and reading what the machine is.
    Probe,
    /// The `dcc` user and this Mac's key there.
    User,
    /// Downloading and checking the engine.
    Engine,
    /// The user service, until its API answers.
    Service,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Started(Step),
    /// With what to say under the step ("Ubuntu 26.04 · x86_64 · …").
    Done(Step, Option<String>),
}

/// Why adding stopped, and whether the machine was changed by then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallError {
    /// Could not log in or the connection dropped.
    Ssh(Step, SshError),
    /// The probe found what keeps DCC from running there; nothing changed.
    Blocked(Vec<Problem>),
    /// A step ran and failed: what it printed, for "Copiar detalhes".
    Step {
        step: Step,
        reason: String,
        details: String,
    },
}

impl InstallError {
    /// Whether anything on the machine changed before it stopped.
    pub fn changed(&self) -> bool {
        match self {
            Self::Blocked(_) => false,
            Self::Ssh(step, _) | Self::Step { step, .. } => *step != Step::Probe,
        }
    }
}

/// A machine with DCC running, reached from now on with DCC's key.
#[derive(Clone, Debug)]
pub struct Installed {
    pub target: Target,
    pub probe: Probe,
    pub version: String,
    pub port: u16,
}

const PROBE_LIMIT: Duration = Duration::from_secs(40);
const USER_LIMIT: Duration = Duration::from_secs(40);
/// The engine is ~230 MB unpacked; a slow line needs minutes.
const ENGINE_LIMIT: Duration = Duration::from_secs(15 * 60);
const SERVICE_LIMIT: Duration = Duration::from_secs(90);

/// The Mac's time zone name, for the service (`/etc/localtime`).
pub fn local_time_zone() -> Option<String> {
    let link = std::fs::read_link("/etc/localtime").ok()?;
    let text = link.to_string_lossy();
    text.split("zoneinfo/").nth(1).map(str::to_string)
}

async fn step(
    dir: &Path,
    target: &Target,
    auth: &Auth,
    which: Step,
    script: &str,
    limit: Duration,
) -> Result<Vec<(String, String)>, InstallError> {
    let ran = ssh::run(dir, target, auth, script, limit)
        .await
        .map_err(|error| InstallError::Ssh(which, error))?;
    let (values, done) = scripts::read(&ran.stdout);
    if done {
        return Ok(values);
    }
    let reason = scripts::value(&values, "error")
        .map(reason_for)
        .unwrap_or_else(|| "o passo parou no meio".to_string());
    Err(InstallError::Step {
        step: which,
        reason,
        details: format!("{}\n{}", ran.stdout.trim(), ran.stderr.trim())
            .trim()
            .to_string(),
    })
}

/// What a step's `error=` means, in Portuguese.
fn reason_for(code: &str) -> String {
    match code {
        "checksum" => "o pacote baixado não confere com o hash da release".to_string(),
        "no-release" => "não achei uma versão do DCC para baixar".to_string(),
        "no-answer" => "o serviço subiu mas não respondeu em 30 s".to_string(),
        other => other.to_string(),
    }
}

/// Adds the machine: every step in order, `on` told as each starts and ends.
pub async fn install(
    dir: &Path,
    target: &Target,
    auth: &Auth,
    version: &str,
    time_zone: Option<&str>,
    mut on: impl FnMut(Event),
) -> Result<Installed, InstallError> {
    on(Event::Started(Step::Probe));
    let ran = ssh::run(dir, target, auth, probe::SCRIPT, PROBE_LIMIT)
        .await
        .map_err(|error| InstallError::Ssh(Step::Probe, error))?;
    let found = probe::parse(&ran.stdout).ok_or_else(|| InstallError::Step {
        step: Step::Probe,
        reason: "a máquina não rodou a sonda".to_string(),
        details: format!("{}\n{}", ran.stdout.trim(), ran.stderr.trim()),
    })?;
    let blocking: Vec<Problem> = probe::problems(&found)
        .into_iter()
        .filter(|problem| problem.blocking)
        .collect();
    if !blocking.is_empty() {
        return Err(InstallError::Blocked(blocking));
    }
    let (os, arch) = probe::target(&found).expect("checked by problems");
    on(Event::Done(Step::Probe, Some(probe::summary(&found))));

    on(Event::Started(Step::User));
    let public_key = ssh::ensure_key(dir)
        .await
        .map_err(|error| InstallError::Ssh(Step::User, error))?;
    let service_target = if found.root {
        step(
            dir,
            target,
            auth,
            Step::User,
            &scripts::user(&public_key),
            USER_LIMIT,
        )
        .await?;
        Target {
            user: scripts::SERVICE_USER.to_string(),
            ..target.clone()
        }
    } else {
        step(
            dir,
            target,
            auth,
            Step::User,
            &scripts::own_key(&public_key),
            USER_LIMIT,
        )
        .await?;
        target.clone()
    };
    let note = if found.root {
        format!(
            "Entrou como root; o DCC roda como {}, com a mesma chave",
            scripts::SERVICE_USER
        )
    } else {
        format!("O DCC roda como {}", target.user)
    };
    on(Event::Done(Step::User, Some(note)));

    // From here on, DCC's own key.
    let keys = Auth::Keys;
    on(Event::Started(Step::Engine));
    let values = step(
        dir,
        &service_target,
        &keys,
        Step::Engine,
        &scripts::engine(version, os, arch),
        ENGINE_LIMIT,
    )
    .await?;
    let installed = scripts::value(&values, "version")
        .unwrap_or(version)
        .to_string();
    on(Event::Done(Step::Engine, Some(format!("DCC {installed}"))));

    on(Event::Started(Step::Service));
    let values = step(
        dir,
        &service_target,
        &keys,
        Step::Service,
        &scripts::service(time_zone),
        SERVICE_LIMIT,
    )
    .await?;
    let port = scripts::value(&values, "port")
        .and_then(|port| port.parse().ok())
        .unwrap_or(9876);
    on(Event::Done(Step::Service, None));

    Ok(Installed {
        target: service_target,
        probe: found,
        version: installed,
        port,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_stop_after_the_probe_changed_the_machine() {
        assert!(!InstallError::Blocked(Vec::new()).changed());
        assert!(!InstallError::Ssh(Step::Probe, SshError::Denied).changed());
        assert!(InstallError::Step {
            step: Step::Engine,
            reason: String::new(),
            details: String::new(),
        }
        .changed());
        assert_eq!(
            reason_for("checksum"),
            "o pacote baixado não confere com o hash da release"
        );
    }
}
