//! The folders of a project the agents' suggestions look at
//! (`dcc_core::domain::agent_suggestions`).

use std::fs;
use std::path::Path;

use dcc_core::domain::agent_suggestions::{visible_folder, ProjectFolders, WORKFLOWS_FOLDER};

/// The folders of the project at `root` the suggestion looks at.
pub fn scan_folders(root: &Path) -> ProjectFolders {
    let folders = |dir: &Path| -> Vec<String> {
        let Ok(entries) = fs::read_dir(dir) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| visible_folder(name))
            .collect()
    };
    let top = folders(root);
    let apps = if top.iter().any(|name| name == "apps") {
        folders(&root.join("apps"))
    } else {
        Vec::new()
    };
    ProjectFolders {
        top,
        apps,
        workflows: root.join(WORKFLOWS_FOLDER).is_dir(),
    }
}
