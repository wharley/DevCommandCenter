//! Which DCC project a folder belongs to, for a host that only knows the
//! folder it opened (Claude Code or Codex with the DCC plugin): no task, no
//! sidebar. Nothing is registered; the answer is the project id DCC already
//! uses for that folder, or the one it would give it, so the memory kept
//! under that id is the same whether the work happens in DCC or in the host.

use crate::application::linked_task::{
    infer_project_id_from_workspace_root, normalize_workspace_root,
};

/// A project of the person's, as `dcc_repositories` has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownProject {
    pub project_id: String,
    pub root_path: String,
}

/// A DCC task's own checkout (`dcc_workspaces.worktree_path`) and the
/// project folder it was cut from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownCheckout {
    pub project_id: String,
    pub root_path: String,
    pub checkout_path: String,
}

/// The project a folder belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderProject {
    pub project_id: String,
    /// The project's main checkout: where `.devcommandcenter/rules/` is read.
    pub root_path: String,
    /// DCC already knows this project; otherwise the id is the one DCC would
    /// give the folder when it is opened there.
    pub registered: bool,
}

/// `cwd` as the host gave it (and, when it differs, the same folder with
/// links resolved); `git_main_root` the main checkout of the repository
/// `cwd` is in, when it is in one (a linked worktree answers with the folder
/// it was added from).
pub fn resolve_folder_project(
    cwds: &[&str],
    git_main_root: Option<&str>,
    projects: &[KnownProject],
    checkouts: &[KnownCheckout],
) -> FolderProject {
    let cwds: Vec<String> = cwds
        .iter()
        .map(|path| normalize_workspace_root(path.trim()))
        .filter(|path| !path.is_empty())
        .collect();
    let git_main_root = git_main_root
        .map(|path| normalize_workspace_root(path.trim()))
        .filter(|path| !path.is_empty());

    // A DCC task's checkout: the task knows its project.
    if let Some(checkout) = deepest(checkouts, &cwds, |checkout| &checkout.checkout_path) {
        return FolderProject {
            project_id: checkout.project_id.clone(),
            root_path: normalize_workspace_root(&checkout.root_path),
            registered: true,
        };
    }
    // A folder inside a project, the most specific one (a project can be a
    // folder of a monorepo that is a project too).
    if let Some(project) = deepest(projects, &cwds, |project| &project.root_path) {
        return registered(project);
    }
    // A worktree made outside DCC: its repository's main checkout is a project.
    if let Some(root) = &git_main_root {
        if let Some(project) = projects
            .iter()
            .find(|project| normalize_workspace_root(&project.root_path) == *root)
        {
            return registered(project);
        }
    }
    let root_path = git_main_root
        .or_else(|| cwds.first().cloned())
        .unwrap_or_default();
    FolderProject {
        project_id: infer_project_id_from_workspace_root(&root_path),
        root_path,
        registered: false,
    }
}

fn registered(project: &KnownProject) -> FolderProject {
    FolderProject {
        project_id: project.project_id.clone(),
        root_path: normalize_workspace_root(&project.root_path),
        registered: true,
    }
}

/// The entry whose folder holds one of `cwds`, the most specific first.
fn deepest<'a, T>(
    entries: &'a [T],
    cwds: &[String],
    folder: impl Fn(&T) -> &String,
) -> Option<&'a T> {
    entries
        .iter()
        .filter_map(|entry| {
            let root = normalize_workspace_root(folder(entry).trim());
            (!root.is_empty() && cwds.iter().any(|cwd| is_within(cwd, &root)))
                .then_some((root.len(), entry))
        })
        .max_by_key(|(depth, _)| *depth)
        .map(|(_, entry)| entry)
}

/// `path` is `root` or a folder under it (`/a/app2` is not under `/a/app`).
fn is_within(path: &str, root: &str) -> bool {
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(id: &str, root: &str) -> KnownProject {
        KnownProject {
            project_id: id.into(),
            root_path: root.into(),
        }
    }

    fn checkout(id: &str, root: &str, path: &str) -> KnownCheckout {
        KnownCheckout {
            project_id: id.into(),
            root_path: root.into(),
            checkout_path: path.into(),
        }
    }

    #[test]
    fn a_registered_project_keeps_its_own_id() {
        let projects = [project("ideia-mvr2kn4e", "/p/cmdori")];
        let found = resolve_folder_project(&["/p/cmdori/src"], Some("/p/cmdori"), &projects, &[]);
        assert_eq!(found.project_id, "ideia-mvr2kn4e");
        assert_eq!(found.root_path, "/p/cmdori");
        assert!(found.registered);
    }

    #[test]
    fn a_task_checkout_answers_with_its_project() {
        let projects = [project("shop", "/p/shop")];
        let checkouts = [checkout("shop", "/p/shop", "/p/.dcc-worktrees/main-1")];
        let found = resolve_folder_project(
            &["/p/.dcc-worktrees/main-1/web"],
            Some("/p/shop"),
            &projects,
            &checkouts,
        );
        assert_eq!(found.project_id, "shop");
        assert_eq!(found.root_path, "/p/shop");
    }

    #[test]
    fn a_worktree_made_outside_dcc_follows_its_main_checkout() {
        let projects = [project("shop", "/p/shop")];
        let found = resolve_folder_project(&["/tmp/shop-fix"], Some("/p/shop"), &projects, &[]);
        assert_eq!(found.project_id, "shop");
        assert!(found.registered);
    }

    #[test]
    fn a_folder_dcc_never_saw_gets_the_id_dcc_would_give_it() {
        let found = resolve_folder_project(&["/code/Meu App/api"], Some("/code/Meu App"), &[], &[]);
        assert_eq!(found.project_id, "meu-app");
        assert_eq!(found.root_path, "/code/Meu App");
        assert!(!found.registered);

        let no_git = resolve_folder_project(&["/notes/"], None, &[], &[]);
        assert_eq!(
            (no_git.project_id.as_str(), no_git.root_path.as_str()),
            ("notes", "/notes")
        );
    }

    #[test]
    fn a_sibling_with_a_longer_name_is_not_inside() {
        let projects = [project("app", "/p/app")];
        let found = resolve_folder_project(&["/p/app2"], None, &projects, &[]);
        assert_eq!(found.project_id, "app2");
        assert!(!found.registered);
    }

    #[test]
    fn the_most_specific_project_wins_and_links_resolve() {
        let projects = [project("mono", "/p/mono"), project("web", "/p/mono/web")];
        let found = resolve_folder_project(
            &["/var/link/web", "/p/mono/web/src"],
            Some("/p/mono"),
            &projects,
            &[],
        );
        assert_eq!(found.project_id, "web");
        assert_eq!(found.root_path, "/p/mono/web");
    }
}
