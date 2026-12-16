//! A machine's SSH address, when this computer reaches it with DCC's key
//! (`server_install`): kept by machine in `~/.dcc/ssh/routes.json` when
//! "Adicionar servidor" pairs it, or when the person gives it on the
//! machine's page. It carries what the relay should not: a task's ports
//! (`ssh -L`, Orca/Superset/T3) and, later, the machine's API itself.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::server_install::ssh::Target;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshRoute {
    pub input: String,
    pub host: String,
    pub port: u16,
    pub user: String,
}

impl SshRoute {
    pub fn of(target: &Target) -> Self {
        Self {
            input: target.input.clone(),
            host: target.host.clone(),
            port: target.port,
            user: target.user.clone(),
        }
    }

    pub fn target(&self) -> Target {
        Target {
            input: self.input.clone(),
            host: self.host.clone(),
            port: self.port,
            user: self.user.clone(),
        }
    }

    /// "dcc@189.24.2.232", as the page says it.
    pub fn address(&self) -> String {
        if self.port == 22 {
            format!("{}@{}", self.user, self.host)
        } else {
            format!("{}@{}:{}", self.user, self.host, self.port)
        }
    }
}

fn file(dir: &Path) -> PathBuf {
    dir.join("routes.json")
}

pub fn all(dir: &Path) -> BTreeMap<String, SshRoute> {
    std::fs::read(file(dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn route(dir: &Path, machine_id: &str) -> Option<SshRoute> {
    all(dir).remove(machine_id)
}

fn write(dir: &Path, routes: &BTreeMap<String, SshRoute>) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let bytes = serde_json::to_vec_pretty(routes).map_err(std::io::Error::other)?;
    let temp = file(dir).with_extension("json.tmp");
    std::fs::write(&temp, bytes)?;
    std::fs::rename(temp, file(dir))
}

pub fn save(dir: &Path, machine_id: &str, route: SshRoute) -> std::io::Result<()> {
    let mut routes = all(dir);
    routes.insert(machine_id.to_string(), route);
    write(dir, &routes)
}

pub fn forget(dir: &Path, machine_id: &str) -> std::io::Result<()> {
    let mut routes = all(dir);
    if routes.remove(machine_id).is_some() {
        write(dir, &routes)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_route_is_kept_by_machine_and_forgotten_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let kept = SshRoute {
            input: "vps".into(),
            host: "189.24.2.232".into(),
            port: 22,
            user: "dcc".into(),
        };
        save(dir.path(), "m-1", kept.clone()).unwrap();
        assert_eq!(route(dir.path(), "m-1"), Some(kept.clone()));
        assert_eq!(kept.address(), "dcc@189.24.2.232");
        assert_eq!(kept.target().user, "dcc");
        forget(dir.path(), "m-1").unwrap();
        assert!(all(dir.path()).is_empty());
    }
}
