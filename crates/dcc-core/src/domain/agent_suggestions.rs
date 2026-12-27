//! The team a project's folders suggest when it joins DCC (Synara's project
//! scan): Frontend, Backend and Mobile by folder name at the top or under
//! `apps/`, CI from `.github/workflows`; at most three, no model involved.
//! The Coordinator shows it as a card and nothing is made before a click.
//! The folders become the agent's own ("Pastas", `agent_specialty`), as
//! Synara's scan fills a mate's scope; "Novo agente" asks the same scan
//! for the template picked (`template_paths`).

use super::agent::ResidentAgentDraft;
use super::agent_templates::template_draft;

/// Most agents one project suggests.
pub const MAX_SUGGESTED_AGENTS: usize = 3;

const FRONTEND_FOLDERS: &[&str] = &["web", "frontend", "client", "site", "landing"];
const BACKEND_FOLDERS: &[&str] = &["api", "server", "backend", "services", "engine"];
const MOBILE_FOLDERS: &[&str] = &["ios", "android", "mobile"];
/// Folders never looked into.
pub const SKIPPED_FOLDERS: &[&str] = &["node_modules", "target", "vendor", "dist", "build", "Pods"];
/// Where a CI suggestion points.
pub const WORKFLOWS_FOLDER: &str = ".github/workflows";

/// What the scan saw of a project, by folder name.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProjectFolders {
    /// The folders at the top of the project.
    pub top: Vec<String>,
    /// The folders under `apps/`, when there is one.
    pub apps: Vec<String>,
    /// `.github/workflows` is there.
    pub workflows: bool,
}

/// One agent the folders suggest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuggestedAgent {
    /// The template it starts from (`agent_templates`).
    pub template: &'static str,
    /// The folders it is about, relative to the project.
    pub folders: Vec<String>,
}

/// A folder the scan looks at: not hidden, not build output.
pub fn visible_folder(name: &str) -> bool {
    !name.starts_with('.') && !SKIPPED_FOLDERS.contains(&name)
}

/// What `folders` suggest, in the order Frontend, Backend, Mobile, CI.
pub fn suggest_agents(folders: &ProjectFolders) -> Vec<SuggestedAgent> {
    let mut suggested = every_kind(folders);
    suggested.truncate(MAX_SUGGESTED_AGENTS);
    suggested
}

/// The paths of an agent about `folders`: `apps/web/**`; CI watches all
/// of `.github` (Synara's scope).
pub fn folder_paths(folders: &[String]) -> Vec<String> {
    folders
        .iter()
        .map(|folder| match folder.as_str() {
            WORKFLOWS_FOLDER => ".github/**".to_string(),
            folder => format!("{folder}/**"),
        })
        .collect()
}

/// The paths the scan of each project finds for `template`, once each;
/// none when the projects have no folder of that kind.
pub fn template_paths(template: &str, projects: &[ProjectFolders]) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for folders in projects {
        for agent in every_kind(folders) {
            if agent.template != template {
                continue;
            }
            for path in folder_paths(&agent.folders) {
                if !paths.contains(&path) {
                    paths.push(path);
                }
            }
        }
    }
    paths
}

/// Every kind the folders show, CI last, none left out.
fn every_kind(folders: &ProjectFolders) -> Vec<SuggestedAgent> {
    let kinds: [(&'static str, &[&str]); 3] = [
        ("frontend", FRONTEND_FOLDERS),
        ("backend", BACKEND_FOLDERS),
        ("mobile", MOBILE_FOLDERS),
    ];
    let mut found: Vec<Vec<String>> = vec![Vec::new(); kinds.len()];
    let mut place = |name: &str, folder: String| {
        let lower = name.to_lowercase();
        if let Some(at) = kinds
            .iter()
            .position(|(_, names)| names.contains(&lower.as_str()))
        {
            found[at].push(folder);
        }
    };
    let sorted = |names: &[String]| {
        let mut names: Vec<String> = names
            .iter()
            .filter(|name| visible_folder(name))
            .cloned()
            .collect();
        names.sort();
        names
    };
    for name in sorted(&folders.top) {
        place(&name, name.clone());
        if name == "apps" {
            for child in sorted(&folders.apps) {
                place(&child, format!("apps/{child}"));
            }
        }
    }
    let mut suggested: Vec<SuggestedAgent> = kinds
        .iter()
        .zip(found)
        .filter(|(_, folders)| !folders.is_empty())
        .map(|((template, _), folders)| SuggestedAgent { template, folders })
        .collect();
    if folders.workflows {
        suggested.push(SuggestedAgent {
            template: "ci",
            folders: vec![WORKFLOWS_FOLDER.to_string()],
        });
    }
    suggested
}

/// `name`, or `name · project` when the team has a `name` already; `None`
/// when both are taken (that one is there already).
pub fn free_name(name: &str, project: &str, taken: &[String]) -> Option<String> {
    let used = |candidate: &str| {
        taken
            .iter()
            .any(|existing| existing.trim().eq_ignore_ascii_case(candidate.trim()))
    };
    if !used(name) {
        return Some(name.to_string());
    }
    let longer = format!("{name} · {}", project.trim());
    (!used(&longer)).then_some(longer)
}

/// The agent a suggestion makes for `project_id`: the template's look and
/// guidance, `does` as its one line, its folders as its own.
pub fn suggested_draft(
    suggestion: &SuggestedAgent,
    name: &str,
    does: &str,
    project_id: &str,
) -> Option<ResidentAgentDraft> {
    let mut draft = template_draft(suggestion.template, name)?;
    draft.extra_instructions = draft.role;
    draft.role = does.trim().to_string();
    draft.projects = vec![project_id.to_string()];
    draft.paths = folder_paths(&suggestion.folders);
    Some(draft)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn the_folders_suggest_at_most_three_agents() {
        let suggested = suggest_agents(&ProjectFolders {
            top: names(&["apps", "api", "node_modules", ".git", "docs"]),
            apps: names(&["web", "ios", "dist"]),
            workflows: true,
        });
        let got: Vec<(&str, Vec<String>)> = suggested
            .iter()
            .map(|agent| (agent.template, agent.folders.clone()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("frontend", names(&["apps/web"])),
                ("backend", names(&["api"])),
                ("mobile", names(&["apps/ios"])),
            ]
        );
        // Fewer kinds leave room for CI.
        let suggested = suggest_agents(&ProjectFolders {
            top: names(&["Server", "src"]),
            apps: Vec::new(),
            workflows: true,
        });
        assert_eq!(suggested[0].template, "backend");
        assert_eq!(suggested[0].folders, names(&["Server"]));
        assert_eq!(suggested[1].template, "ci");
        // Nothing known: nothing suggested.
        assert!(
            suggest_agents(&ProjectFolders {
                top: names(&["src", "lib"]),
                ..Default::default()
            })
            .is_empty()
        );
    }

    #[test]
    fn a_name_taken_gets_the_project_and_both_taken_none() {
        let taken = names(&["frontend"]);
        assert_eq!(
            free_name("Frontend", "shop", &taken).as_deref(),
            Some("Frontend · shop")
        );
        assert_eq!(
            free_name("Backend", "shop", &taken).as_deref(),
            Some("Backend")
        );
        let taken = names(&["Frontend", "Frontend · shop"]);
        assert_eq!(free_name("Frontend", "shop", &taken), None);
    }

    #[test]
    fn a_suggestion_works_in_its_project_and_its_folders() {
        let suggestion = SuggestedAgent {
            template: "frontend",
            folders: names(&["apps/web", "site"]),
        };
        let draft = suggested_draft(&suggestion, "Frontend", "Cuida de telas", "p-1").unwrap();
        assert_eq!(draft.role, "Cuida de telas");
        assert!(
            draft
                .extra_instructions
                .starts_with("You own the user interface")
        );
        assert_eq!(draft.projects, names(&["p-1"]));
        assert_eq!(draft.paths, names(&["apps/web/**", "site/**"]));
        assert_eq!(draft.avatar.shape, "drop");
        draft.normalized().unwrap();
    }

    #[test]
    fn a_template_finds_its_folders_in_each_project_even_past_three() {
        let shop = ProjectFolders {
            top: names(&["apps", "api", "server"]),
            apps: names(&["web", "ios"]),
            workflows: true,
        };
        let site = ProjectFolders {
            top: names(&["web"]),
            ..Default::default()
        };
        let both = [shop.clone(), site];
        assert_eq!(
            template_paths("frontend", &both),
            names(&["apps/web/**", "web/**"])
        );
        assert_eq!(
            template_paths("backend", &both),
            names(&["api/**", "server/**"])
        );
        // CI is the fourth kind in the shop: not suggested, still found.
        assert_eq!(suggest_agents(&shop).len(), 3);
        assert_eq!(template_paths("ci", &[shop]), names(&[".github/**"]));
        assert!(template_paths("qa", &both).is_empty());
    }
}
