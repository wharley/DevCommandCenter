//! How this machine reaches a repository another computer asked it to clone:
//! over HTTPS, with the account signed in here that has access to it. Known
//! before the clone starts, so what is missing is said as what to do about
//! it and not as what git printed.

use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use dcc_core::domain::forge::ForgeCliProvider;

use crate::forge::accounts::{backend_for, login_with_access};
use crate::forge::detect::detect_provider_for_repo;
use crate::forge::https_remote::https_address;
use crate::forge::remote::parse_remote;
use crate::git_access::GitAccess;
use crate::git_command::{configure_git_command, GIT_NETWORK_TIMEOUT};
use crate::process::run_command_with_timeout;

const REACH_TIMEOUT: Duration = Duration::from_secs(6);

#[derive(Clone, Debug)]
pub struct CloneSource {
    pub url: String,
    pub access: GitAccess,
    /// The account that has access; `None` when it needs none.
    pub login: Option<String>,
}

/// Why this machine cannot clone it, for a sentence or for a screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub host: String,
    pub provider: Option<ForgeCliProvider>,
    pub repository: String,
    /// Who is signed in there; none of them has access.
    pub logins: Vec<String>,
    pub reaches: bool,
}

/// What the machine can do, so the choice is tested without a network.
trait Machine {
    fn logins(&self, provider: ForgeCliProvider, host: &str) -> Vec<String>;
    fn login_with_access(
        &self,
        provider: ForgeCliProvider,
        host: &str,
        logins: &[String],
        owner: &str,
        name: &str,
    ) -> Option<String>;
    fn sign_in(&self, provider: ForgeCliProvider, host: &str, login: &str) -> Option<GitAccess>;
    fn reads(&self, url: &str, access: &GitAccess) -> bool;
    /// Whether a connection opens to `host` or `host:port` (443 when bare).
    fn reaches(&self, host: &str) -> bool;
}

/// Where to clone `url` from, and signed in as whom.
pub fn resolve(url: &str) -> Result<CloneSource, Refusal> {
    resolve_with(&ThisMachine, url, || {
        https_address(url)
            .or_else(|| Some(url.trim().to_string()))
            .and_then(|address| detect_provider_for_repo(Some(&address), None))
    })
}

/// Where an SSH address connects, as `host:port`.
fn ssh_door(address: &str, host: &str) -> Option<String> {
    if address.starts_with("https://") || address.starts_with("http://") {
        return None;
    }
    let host = host.split(':').next().unwrap_or(host);
    let port = address
        .strip_prefix("ssh://")
        .and_then(|rest| rest.split('/').next())
        .and_then(|authority| authority.rsplit_once(':'))
        .map_or("22", |(_, port)| port);
    Some(format!("{host}:{port}"))
}

fn resolve_with(
    machine: &impl Machine,
    url: &str,
    provider: impl FnOnce() -> Option<ForgeCliProvider>,
) -> Result<CloneSource, Refusal> {
    let original = url.trim();
    let address = https_address(original).unwrap_or_else(|| original.to_string());
    let remote = address
        .starts_with("https://")
        .then(|| parse_remote(&address))
        .flatten();
    let Some(remote) = remote else {
        // Not a forge's address: git clones it as it was written.
        return Ok(CloneSource {
            url: original.to_string(),
            access: GitAccess::default(),
            login: None,
        });
    };
    // Asked first: a host behind a VPN leaves git waiting a minute for each
    // address, and there is nothing to sign in to.
    if !machine.reaches(&remote.host) {
        let open = GitAccess::default();
        let key = ssh_door(original, &remote.host).is_some_and(|door| machine.reaches(&door))
            && machine.reads(original, &open);
        return if key {
            Ok(CloneSource {
                url: original.to_string(),
                access: open,
                login: None,
            })
        } else {
            Err(Refusal {
                repository: format!("{}/{}", remote.namespace, remote.repo),
                host: remote.host,
                provider: None,
                logins: Vec::new(),
                reaches: false,
            })
        };
    }
    let provider = provider();
    let logins = provider.map_or_else(Vec::new, |provider| machine.logins(provider, &remote.host));
    if let Some(provider) = provider {
        let access = machine
            .login_with_access(
                provider,
                &remote.host,
                &logins,
                &remote.namespace,
                &remote.repo,
            )
            .and_then(|login| {
                let access = machine.sign_in(provider, &remote.host, &login)?;
                Some((access, login))
            });
        if let Some((access, login)) = access {
            return Ok(CloneSource {
                url: address,
                access,
                login: Some(login),
            });
        }
    }
    // A public repository, or a credential git has here on its own; then an
    // SSH key the person put on the machine.
    let open = GitAccess::default();
    for candidate in [address.as_str(), original] {
        if machine.reads(candidate, &open) {
            return Ok(CloneSource {
                url: candidate.to_string(),
                access: open,
                login: None,
            });
        }
    }
    Err(Refusal {
        repository: format!("{}/{}", remote.namespace, remote.repo),
        reaches: true,
        host: remote.host,
        provider,
        logins,
    })
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (host, repository) = (&self.host, &self.repository);
        if !self.reaches {
            return f.write_str(&crate::forge::account_sign_in::unreachable(host));
        }
        match self.logins.as_slice() {
            [] => write!(f, "Esta máquina ainda não tem conta em {host}. Entre na conta que tem acesso a {repository}."),
            [login] => write!(f, "A conta {login}, desta máquina, não tem acesso a {repository} em {host}. Entre na conta que tem."),
            many => write!(
                f,
                "Nenhuma conta desta máquina em {host} ({}) tem acesso a {repository}. Entre na conta que tem.",
                many.join(", ")
            ),
        }
    }
}

struct ThisMachine;

impl Machine for ThisMachine {
    fn logins(&self, provider: ForgeCliProvider, host: &str) -> Vec<String> {
        // Read again: the person may have just signed in.
        backend_for(provider)
            .list_logins(host, true)
            .unwrap_or_default()
    }

    fn login_with_access(
        &self,
        provider: ForgeCliProvider,
        host: &str,
        logins: &[String],
        owner: &str,
        name: &str,
    ) -> Option<String> {
        login_with_access(backend_for(provider), host, logins, owner, name)
    }

    fn sign_in(&self, provider: ForgeCliProvider, host: &str, login: &str) -> Option<GitAccess> {
        let context = backend_for(provider)
            .resolve_auth_context(host, Some(login))
            .ok()??;
        Some(GitAccess::https(host, &context.git_http_authorization))
    }

    fn reads(&self, url: &str, access: &GitAccess) -> bool {
        run_command_with_timeout(
            "git",
            |command| {
                configure_git_command(command);
                command.args(["ls-remote", "--", url, "HEAD"]);
                command.envs(access.env().iter().map(|(key, value)| (key, value)));
            },
            GIT_NETWORK_TIMEOUT,
        )
        .is_ok_and(|output| output.status.success())
    }

    fn reaches(&self, host: &str) -> bool {
        reaches(host)
    }
}

/// Whether this computer opens a connection to the host at all. Behind a
/// proxy only the request itself can tell.
pub fn reaches(host: &str) -> bool {
    let proxied = ["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"]
        .iter()
        .any(|name| std::env::var(name).is_ok_and(|value| !value.is_empty()));
    if proxied {
        return true;
    }
    let address = if host.contains(':') {
        host.to_string()
    } else {
        format!("{host}:443")
    };
    address.to_socket_addrs().is_ok_and(|addresses| {
        addresses
            .take(2)
            .any(|address| TcpStream::connect_timeout(&address, REACH_TIMEOUT).is_ok())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        logins: Vec<&'static str>,
        with_access: Option<&'static str>,
        reads: Vec<&'static str>,
        /// What does not answer: a host, or `host:port`.
        closed: Vec<&'static str>,
    }

    impl Machine for Fake {
        fn logins(&self, _: ForgeCliProvider, _: &str) -> Vec<String> {
            self.logins.iter().map(ToString::to_string).collect()
        }
        fn login_with_access(
            &self,
            _: ForgeCliProvider,
            _: &str,
            logins: &[String],
            owner: &str,
            name: &str,
        ) -> Option<String> {
            assert_eq!((owner, name), ("acme", "app"));
            logins
                .iter()
                .find(|login| Some(login.as_str()) == self.with_access)
                .cloned()
        }
        fn sign_in(&self, _: ForgeCliProvider, host: &str, login: &str) -> Option<GitAccess> {
            Some(GitAccess::https(host, login))
        }
        fn reads(&self, url: &str, _: &GitAccess) -> bool {
            // Git would wait a minute for a host that does not answer.
            let door = ssh_door(url, "github.com").unwrap_or_else(|| "github.com".into());
            assert!(!self.closed.contains(&door.as_str()), "{url}");
            self.reads.contains(&url)
        }
        fn reaches(&self, host: &str) -> bool {
            !self.closed.contains(&host)
        }
    }

    const SSH: &str = "git@github.com:acme/app.git";
    const HTTPS: &str = "https://github.com/acme/app.git";
    const GITHUB: Option<ForgeCliProvider> = Some(ForgeCliProvider::Github);

    #[test]
    fn an_ssh_project_is_cloned_over_https_with_the_account_that_has_it() {
        let machine = Fake {
            logins: vec!["ana", "ana-acme"],
            with_access: Some("ana-acme"),
            ..Fake::default()
        };
        let source = resolve_with(&machine, SSH, || GITHUB).unwrap();
        assert_eq!(source.url, HTTPS);
        assert_eq!(source.login.as_deref(), Some("ana-acme"));
        assert!(!source.access.env().is_empty());
    }

    #[test]
    fn a_public_project_needs_no_account() {
        let machine = Fake {
            reads: vec![HTTPS],
            ..Fake::default()
        };
        let source = resolve_with(&machine, SSH, || GITHUB).unwrap();
        assert_eq!(source.url, HTTPS);
        assert_eq!(source.login, None);
        assert!(source.access.env().is_empty());
    }

    #[test]
    fn a_key_the_person_put_on_the_machine_still_works() {
        let machine = Fake {
            reads: vec![SSH],
            ..Fake::default()
        };
        assert_eq!(resolve_with(&machine, SSH, || GITHUB).unwrap().url, SSH);
    }

    /// HTTPS closed and SSH open: the key still clones.
    #[test]
    fn a_key_works_where_only_ssh_answers() {
        let machine = Fake {
            reads: vec![SSH],
            closed: vec!["github.com"],
            ..Fake::default()
        };
        assert_eq!(resolve_with(&machine, SSH, || GITHUB).unwrap().url, SSH);
        assert_eq!(
            ssh_door("ssh://git@git.acme.com:2222/acme/app.git", "git.acme.com").as_deref(),
            Some("git.acme.com:2222")
        );
        assert_eq!(ssh_door(HTTPS, "github.com"), None);
    }

    #[test]
    fn what_is_missing_is_said_before_cloning() {
        let said = |machine: Fake| {
            resolve_with(&machine, SSH, || GITHUB)
                .unwrap_err()
                .to_string()
        };
        assert!(said(Fake::default()).contains("ainda não tem conta em github.com"));
        assert!(said(Fake {
            logins: vec!["ana"],
            ..Fake::default()
        })
        .contains("A conta ana, desta máquina, não tem acesso a acme/app"));
        assert!(said(Fake {
            logins: vec!["ana", "bia"],
            ..Fake::default()
        })
        .contains("(ana, bia)"));
        assert!(said(Fake {
            logins: vec!["ana"],
            closed: vec!["github.com", "github.com:22"],
            ..Fake::default()
        })
        .contains("não alcança github.com"));
    }

    #[test]
    fn another_kind_of_address_goes_as_it_is() {
        let source = resolve_with(&Fake::default(), "/srv/git/app.git", || None).unwrap();
        assert_eq!(source.url, "/srv/git/app.git");
    }

    /// `DCC_LIVE_CLONE_URLS`: addresses to resolve on this computer, comma
    /// separated. Reads only; says whose access was used, never the token.
    #[test]
    #[ignore = "asks the forges with the accounts signed in here"]
    fn live_addresses_are_resolved_with_the_accounts_of_this_computer() {
        let urls = std::env::var("DCC_LIVE_CLONE_URLS").expect("DCC_LIVE_CLONE_URLS");
        for url in urls.split(',') {
            match resolve(url) {
                Ok(source) => {
                    let signed = !source.access.env().is_empty();
                    println!("{url} -> {} (conta: {signed})", source.url);
                    assert!(ThisMachine.reads(&source.url, &source.access));
                }
                Err(why) => println!("{url} -> {why}"),
            }
        }
    }
}
