//! Which computer's team Agentes last showed, kept in the native app's own
//! `agents-computer.json`: this one, or one paired machine.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The machine shown; none: this computer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamScope {
    pub machine: Option<String>,
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl TeamScope {
    /// Tests give no file: nothing is kept.
    pub fn load(path: Option<&Path>) -> Self {
        let mut scope: Self = path
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        scope.path = path.map(Path::to_path_buf);
        scope
    }

    pub fn set(&mut self, machine: Option<String>) {
        self.machine = machine;
        if let (Some(path), Ok(raw)) = (&self.path, serde_json::to_string(self)) {
            let _ = std::fs::write(path, raw);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TeamScope;

    #[test]
    fn the_computer_picked_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents-computer.json");
        assert_eq!(TeamScope::load(Some(&path)).machine, None);
        TeamScope::load(Some(&path)).set(Some("m-1".into()));
        assert_eq!(TeamScope::load(Some(&path)).machine.as_deref(), Some("m-1"));
    }
}
