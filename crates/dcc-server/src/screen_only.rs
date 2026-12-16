//! "Este Mac só como tela" (T3): the person's computer runs no agent; its
//! tasks go to a machine. Kept beside the database (`screen-only.json`) and
//! read where a task or a turn would start an agent here, so the app, the
//! phone and anything else on this API are refused alike. A machine's own
//! DCC never has it on: its tasks are its work.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const FILE: &str = "screen-only.json";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ScreenOnly {
    pub on: bool,
    /// The machine new tasks go to while it is on (the last one chosen).
    pub machine: Option<String>,
}

pub fn path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(FILE)
}

pub fn load(app_data_dir: &Path) -> ScreenOnly {
    std::fs::read(path(app_data_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save(app_data_dir: &Path, value: &ScreenOnly) -> std::io::Result<()> {
    std::fs::create_dir_all(app_data_dir)?;
    let bytes = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
    let target = path(app_data_dir);
    let temp = target.with_extension("json.tmp");
    std::fs::write(&temp, bytes)?;
    std::fs::rename(temp, target)
}

/// What the person reads when a task or a turn is refused here.
pub const REFUSAL: &str = "Este Mac está só como tela: as tarefas rodam numa máquina. \
     Crie a tarefa numa máquina, ou desligue em Máquinas › Este Mac.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_until_saved_and_kept_with_its_machine() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()), ScreenOnly::default());
        let on = ScreenOnly {
            on: true,
            machine: Some("m1".into()),
        };
        save(dir.path(), &on).unwrap();
        assert_eq!(load(dir.path()), on);
    }
}
