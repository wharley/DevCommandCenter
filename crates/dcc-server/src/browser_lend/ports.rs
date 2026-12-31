//! A machine task's `localhost`, in the DCC Browser of this computer. WebKit
//! never sends `localhost` through a proxy, so the task's servers are
//! brought to the same port here (`machine_ports::forward_same`) while the
//! task has a page open: the one of the address, and the others its folder
//! runs (the page's own API). A port another program of this computer uses
//! is refused: its page would be that program's.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, MutexGuard, OnceLock};

use super::listening::page_may_call;
use crate::device_lend::project;
use crate::machine_ports::{forward_same, SameError};
use crate::machine_ssh;
use crate::server_install::ssh;

/// (machine, task): the ports open here for it.
type InUse = HashMap<(String, String), BTreeSet<u16>>;

fn in_use() -> MutexGuard<'static, InUse> {
    static IN_USE: OnceLock<Mutex<InUse>> = OnceLock::new();
    IN_USE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Whether a page here needs this port of the machine.
pub fn uses(machine: &str, port: u16) -> bool {
    in_use()
        .iter()
        .any(|((of, _), ports)| of == machine && ports.contains(&port))
}

/// The port of `url` on the machine itself; none for any other site.
pub fn own_port(url: &str) -> Option<u16> {
    // `app.localhost` is loopback to a browser too.
    let parsed = url::Url::parse(url).ok()?;
    if parsed
        .domain()
        .is_some_and(|name| name.ends_with(".localhost"))
    {
        return parsed.port_or_known_default();
    }
    project::target(url)
        .filter(|target| !target.expo)
        .map(|target| target.port)
}

/// Whether `url` names a place of a private network: for a machine's task
/// it is the machine's, and here it would be the person's own.
pub fn on_private_network(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    match parsed.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_private() || ip.is_link_local(),
        Some(url::Host::Ipv6(ip)) => {
            let start = ip.segments()[0];
            start & 0xfe00 == 0xfc00
                || start & 0xffc0 == 0xfe80
                || ip
                    .to_ipv4_mapped()
                    .is_some_and(|ip| ip.is_private() || ip.is_link_local() || ip.is_loopback())
        }
        Some(url::Host::Domain(name)) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            name != "localhost"
                && !name.ends_with(".localhost")
                && (!name.contains('.') || name.ends_with(".local"))
        }
        None => false,
    }
}

/// Brings `port` and the task's `others` here. The reason of an error is
/// for the agent, and for the person where the page is theirs.
pub async fn bring(machine: &str, task: &str, port: u16, others: Vec<u16>) -> Result<(), String> {
    let dir = ssh::ssh_dir();
    let route = machine_ssh::route(&dir, machine).ok_or(
        "the user's computer has no SSH address for this machine, set in Máquinas › Portas das tarefas",
    )?;
    let mut ports = vec![port];
    ports.extend(
        others
            .into_iter()
            .filter(|other| *other != port && page_may_call(*other)),
    );
    // Known before they are open: a page that closes lets go of no other's.
    let key = (machine.to_string(), task.to_string());
    let before = in_use().get(&key).cloned();
    in_use().entry(key.clone()).or_default().extend(&ports);
    for port in ports {
        let Err(error) = forward_same(&dir, machine, &route, port).await else {
            continue;
        };
        match before {
            Some(before) => {
                in_use().insert(key, before);
                project::keep(|_| true);
            }
            None => release(machine, task),
        }
        return Err(match error {
            SameError::Taken => {
                format!("port {port} is in use on the user's computer by another program")
            }
            SameError::Failed(why) => {
                format!("the user's computer could not reach port {port} here: {why}")
            }
        });
    }
    Ok(())
}

/// The task has no page here any more: its ports are this computer's again.
pub fn release(machine: &str, task: &str) {
    let had = in_use().remove(&(machine.to_string(), task.to_string()));
    if had.is_some() {
        // Closes the tunnels neither a page nor a simulator needs.
        project::keep(|_| true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_machines_own_addresses_need_a_port() {
        assert_eq!(own_port("http://localhost:3000/login"), Some(3000));
        assert_eq!(own_port("http://127.0.0.1:5173"), Some(5173));
        assert_eq!(own_port("http://0.0.0.0:8080/"), Some(8080));
        assert_eq!(own_port("http://app.localhost:3000/"), Some(3000));
        assert_eq!(own_port("https://vercel.com/"), None);
        assert_eq!(own_port("http://192.168.0.10:3000/"), None);
        for private in [
            "http://192.168.0.1/",
            "http://169.254.169.254/latest",
            "http://[::ffff:10.0.0.1]/",
            "http://roteador/",
            "http://impressora.local/",
        ] {
            assert!(on_private_network(private), "{private}");
        }
        for open in [
            "https://vercel.com/",
            "http://localhost:3000",
            "http://8.8.8.8/",
        ] {
            assert!(!on_private_network(open), "{open}");
        }
    }

    #[test]
    fn a_port_is_used_until_the_last_page_that_needs_it_closes() {
        let key = |task: &str| ("m-ports".to_string(), task.to_string());
        in_use().insert(key("w-1"), BTreeSet::from([3000, 4000]));
        in_use().insert(key("w-2"), BTreeSet::from([4000]));
        assert!(uses("m-ports", 3000));
        assert!(!uses("m-other", 3000));
        release("m-ports", "w-1");
        assert!(!uses("m-ports", 3000));
        assert!(uses("m-ports", 4000));
        release("m-ports", "w-2");
        assert!(!uses("m-ports", 4000));
    }
}
