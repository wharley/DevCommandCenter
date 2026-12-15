//! Adding a server of the person's own as a machine (fase E1 of
//! `docs/PLANO_AMBIENTE_REMOTO.md`, local): reached once by SSH from this
//! Mac, checked, installed as a user service and paired, then used through
//! the relay like any other machine.

pub mod host_key;
pub mod probe;
pub mod ssh;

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
}
