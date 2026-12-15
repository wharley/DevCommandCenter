//! The team's first moments, kept in the native app's own
//! `team-arrival.json`: whether "Diga oi para a sua equipe" was seen, and
//! the projects the Coordinator already looked at for a team
//! (`agent_suggestions`). The first read takes every project there as
//! looked at, so only a project added afterwards gets the card. A
//! project's folders are read here too, off the main thread.

use std::fs;
use std::path::{Path, PathBuf};

use dcc_core::domain::agent_suggestions::{ProjectFolders, WORKFLOWS_FOLDER, visible_folder};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamArrival {
    #[serde(default)]
    pub hello_seen: bool,
    /// Projects already there or answered; `None` before the first read.
    #[serde(default)]
    projects_seen: Option<Vec<String>>,
    /// Teams made from the card, answered only while they are there
    /// (`team_made`).
    #[serde(default)]
    made: Vec<super::team_made::MadeTeam>,
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl TeamArrival {
    /// The stored state; `path` none: kept in memory (tests).
    pub fn load(path: Option<&Path>) -> Self {
        let mut arrival: Self = path
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        arrival.path = path.map(Path::to_path_buf);
        arrival
    }

    /// What another view wrote meanwhile (the page and the room each keep
    /// one), kept before writing.
    fn merge_stored(&mut self) {
        let Some(stored) = self.path.as_deref().map(|path| Self::load(Some(path))) else {
            return;
        };
        self.hello_seen |= stored.hello_seen;
        for team in stored.made {
            super::team_made::put(&mut self.made, team);
        }
        if let Some(theirs) = stored.projects_seen {
            let mine = self.projects_seen.get_or_insert_with(Vec::new);
            for id in theirs {
                if !mine.contains(&id) {
                    mine.push(id);
                }
            }
        }
    }

    fn save(&mut self) {
        self.merge_stored();
        let Some(path) = &self.path else {
            return;
        };
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(self) {
            let _ = fs::write(path, bytes);
        }
    }

    /// The projects of `current` not looked at yet; on the first read
    /// none, and all of them count as looked at from then on.
    pub fn new_projects(&mut self, current: &[String]) -> Vec<String> {
        match &self.projects_seen {
            None => {
                self.projects_seen = Some(current.to_vec());
                self.save();
                Vec::new()
            }
            Some(seen) => current
                .iter()
                .filter(|id| !seen.contains(id))
                .cloned()
                .collect(),
        }
    }

    /// Its team made from the card: answered while those agents are there.
    pub fn mark_made(&mut self, project_id: &str, agent_ids: Vec<String>) {
        super::team_made::put(
            &mut self.made,
            super::team_made::MadeTeam {
                project_id: project_id.to_string(),
                agent_ids,
                at: chrono::Utc::now(),
                gone: false,
            },
        );
        self.save();
    }

    /// What became of the team made for `project` (`team_made`).
    pub fn made_state(
        &self,
        project_id: &str,
        agents: &[String],
    ) -> Option<super::team_made::MadeState> {
        super::team_made::made_state(&self.made, project_id, agents, chrono::Utc::now())
    }

    /// A team made from the card left: its project is a new question.
    pub fn forget_made(&mut self, project_id: &str) {
        if let Some(team) = self
            .made
            .iter()
            .find(|team| team.project_id == project_id && !team.gone)
            .cloned()
        {
            super::team_made::put(
                &mut self.made,
                super::team_made::MadeTeam {
                    gone: true,
                    at: chrono::Utc::now(),
                    ..team
                },
            );
            self.save();
        }
    }

    /// Tests: the teams made from the card, made `minutes` earlier.
    #[cfg(test)]
    pub fn age_made(&mut self, minutes: i64) {
        for team in &mut self.made {
            team.at -= chrono::Duration::minutes(minutes);
        }
    }

    /// "Agora não", or nothing to suggest: the card goes for good.
    pub fn mark_project(&mut self, project_id: &str) {
        let seen = self.projects_seen.get_or_insert_with(Vec::new);
        if !seen.iter().any(|id| id == project_id) {
            seen.push(project_id.to_string());
        }
        self.save();
    }

    /// "Diga oi" answered (or never needed: the person has a team).
    pub fn mark_hello(&mut self) {
        if !self.hello_seen {
            self.hello_seen = true;
            self.save();
        }
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_projects_there_first_never_get_the_card() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("team-arrival.json");
        let mut arrival = TeamArrival::load(Some(&path));
        let ids = |list: &[&str]| list.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        assert!(arrival.new_projects(&ids(&["p-1", "p-2"])).is_empty());
        let mut arrival = TeamArrival::load(Some(&path));
        assert_eq!(
            arrival.new_projects(&ids(&["p-1", "p-2", "p-3"])),
            ids(&["p-3"])
        );
        arrival.mark_project("p-3");
        arrival.mark_hello();
        let mut arrival = TeamArrival::load(Some(&path));
        assert!(arrival.hello_seen);
        assert!(arrival.new_projects(&ids(&["p-1", "p-3"])).is_empty());
    }

    #[test]
    fn the_scan_reads_the_top_the_apps_and_the_workflows() {
        let dir = tempfile::tempdir().unwrap();
        for folder in [
            "apps/web",
            "api",
            "node_modules/x",
            ".github/workflows",
            ".git",
        ] {
            fs::create_dir_all(dir.path().join(folder)).unwrap();
        }
        fs::write(dir.path().join("web"), "a file, not a folder").unwrap();
        let mut folders = scan_folders(dir.path());
        folders.top.sort();
        assert_eq!(folders.top, ["api", "apps"]);
        assert_eq!(folders.apps, ["web"]);
        assert!(folders.workflows);
    }
}
