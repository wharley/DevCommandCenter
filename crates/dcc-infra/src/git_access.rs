//! The account a git transfer signs in with, given to git through its
//! environment (`GIT_CONFIG_*`): never in the command line, where any program
//! of the computer reads it, and never written to the clone's config.

use std::fmt;

use base64::{engine::general_purpose::STANDARD, Engine as _};

#[derive(Clone, Default)]
pub struct GitAccess {
    env: Vec<(String, String)>,
}

impl fmt::Debug for GitAccess {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "GitAccess(signed in: {})", !self.env.is_empty())
    }
}

impl GitAccess {
    /// `authorization` is `user:token`, sent only to `host`.
    pub fn https(host: &str, authorization: &str) -> Self {
        // What DCC itself was started with keeps its place.
        let taken = std::env::var("GIT_CONFIG_COUNT")
            .ok()
            .and_then(|count| count.trim().parse::<usize>().ok())
            .unwrap_or(0);
        Self::https_after(taken, host, authorization)
    }

    fn https_after(taken: usize, host: &str, authorization: &str) -> Self {
        Self {
            env: vec![
                ("GIT_CONFIG_COUNT".into(), (taken + 1).to_string()),
                (
                    format!("GIT_CONFIG_KEY_{taken}"),
                    format!("http.https://{host}/.extraheader"),
                ),
                (
                    format!("GIT_CONFIG_VALUE_{taken}"),
                    format!("AUTHORIZATION: Basic {}", STANDARD.encode(authorization)),
                ),
            ],
        }
    }

    pub fn env(&self) -> &[(String, String)] {
        &self.env
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_account_goes_only_to_its_host() {
        let access = GitAccess::https_after(0, "github.com", "ana:segredo");
        assert_eq!(
            access.env(),
            [
                ("GIT_CONFIG_COUNT".to_string(), "1".to_string()),
                (
                    "GIT_CONFIG_KEY_0".to_string(),
                    "http.https://github.com/.extraheader".to_string()
                ),
                (
                    "GIT_CONFIG_VALUE_0".to_string(),
                    "AUTHORIZATION: Basic YW5hOnNlZ3JlZG8=".to_string()
                ),
            ]
        );
    }

    #[test]
    fn what_was_configured_before_is_kept() {
        let access = GitAccess::https_after(2, "github.com", "ana:segredo");
        assert_eq!(access.env()[0].1, "3");
        assert_eq!(access.env()[1].0, "GIT_CONFIG_KEY_2");
    }

    #[test]
    fn a_log_never_shows_the_account() {
        let shown = format!("{:?}", GitAccess::https("github.com", "ana:segredo"));
        assert_eq!(shown, "GitAccess(signed in: true)");
    }
}
