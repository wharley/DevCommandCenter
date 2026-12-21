//! Adding a server of the person's own as a machine (fase E1 of
//! `docs/PLANO_AMBIENTE_REMOTO.md`, local): reached once by SSH from this
//! Mac, checked, installed as a user service and paired, then used through
//! the relay like any other machine.

pub mod browser_sandbox;
pub mod host_key;
pub mod install;
pub mod jobs;
pub mod pair;
pub mod probe;
pub mod scripts;
pub mod ssh;
pub mod ssh_config;
pub mod upkeep;

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::host_key::Trust;
    use super::ssh::{self, Auth};

    /// Against a real machine: `DCC_PROBE_HOST=root@host DCC_PROBE_DIR=<a
    /// folder with an id_ed25519 that machine accepts> cargo test -p
    /// dcc-server --lib -- --ignored probes_a_real_machine`. Trusts the key
    /// it is shown in that folder's `known_hosts`, then reads the machine.
    #[tokio::test]
    #[ignore]
    async fn probes_a_real_machine() {
        let host = std::env::var("DCC_PROBE_HOST").expect("DCC_PROBE_HOST");
        let dir = std::path::PathBuf::from(std::env::var("DCC_PROBE_DIR").expect("DCC_PROBE_DIR"));
        let (user, input) = host.split_once('@').unwrap();
        let target = ssh::resolve(input, None, Some(user)).await.unwrap();
        let offered = ssh::scan(&target).await.unwrap();
        match ssh::trust_state(&dir, &target, &offered).unwrap() {
            Trust::Known => {}
            Trust::Unknown(key) => {
                eprintln!("trusting {} {}", key.kind, key.fingerprint);
                ssh::trust(&dir, &target, &key).unwrap();
            }
            Trust::Changed { before, now } => {
                panic!("key changed: {before} -> {}", now.fingerprint)
            }
        }
        let ran = ssh::run(
            &dir,
            &target,
            &Auth::Keys,
            super::probe::SCRIPT,
            Duration::from_secs(30),
        )
        .await
        .unwrap();
        let probe = super::probe::parse(&ran.stdout).expect(&ran.stdout);
        eprintln!("{}", super::probe::summary(&probe));
        eprintln!("{probe:?}");
        eprintln!("{:?}", super::probe::problems(&probe));
        assert!(super::probe::target(&probe).is_some());
    }

    /// Installs DCC on a real machine: `DCC_INSTALL_HOST=root@host
    /// DCC_INSTALL_KEY=<a key that machine accepts> DCC_INSTALL_DIR=<an
    /// empty folder for DCC's key and known_hosts> cargo test -p dcc-server
    /// --lib -- --ignored installs_on_a_real_machine --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn installs_on_a_real_machine() {
        let host = std::env::var("DCC_INSTALL_HOST").expect("DCC_INSTALL_HOST");
        let key = std::env::var("DCC_INSTALL_KEY").expect("DCC_INSTALL_KEY");
        let dir =
            std::path::PathBuf::from(std::env::var("DCC_INSTALL_DIR").expect("DCC_INSTALL_DIR"));
        let (user, input) = host.split_once('@').unwrap();
        let target = ssh::resolve(input, None, Some(user)).await.unwrap();
        let offered = ssh::scan(&target).await.unwrap();
        if let Trust::Unknown(key) = ssh::trust_state(&dir, &target, &offered).unwrap() {
            eprintln!("trusting {}", key.fingerprint);
            ssh::trust(&dir, &target, &key).unwrap();
        }
        let installed = super::install::install(
            &dir,
            &target,
            &Auth::KeyFile(key.into()),
            env!("CARGO_PKG_VERSION"),
            super::install::local_time_zone().as_deref(),
            |event| eprintln!("{event:?}"),
        )
        .await
        .unwrap_or_else(|error| panic!("{error:?}"));
        eprintln!(
            "installed {} as {} on port {}",
            installed.version, installed.target.user, installed.port
        );
    }
}
