//! Which repository and account a `dcc_github` read uses: `owner/name`, a DCC
//! project's name or id, or the room's project when left out — and, for a
//! repository DCC knows, the account the Pull Requests hub uses for it
//! (`forge::context`); otherwise the account chosen for github.com.

use std::path::Path;
use std::time::Duration;

use dcc_core::domain::forge::ForgeCliProvider;
use dcc_infra::db::SqliteWorkspaceRepo;
use dcc_infra::forge::context::resolve_workspace_forge_context;
use dcc_infra::forge::github_read::RepoSlug;
use dcc_infra::forge::github_read_run::GithubTarget;
use dcc_infra::forge::remote::parse_remote;
use rusqlite::{Connection, OpenFlags};

const DEFAULT_HOST: &str = "github.com";

/// A repository of a DCC project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnownRepo {
    pub project_id: String,
    pub name: String,
    pub display_name: String,
    pub root_path: String,
    pub remote_url: String,
    pub forge_login: String,
}

impl KnownRepo {
    fn slug(&self) -> Option<(String, RepoSlug)> {
        let remote = parse_remote(&self.remote_url)?;
        let slug = RepoSlug::parse(&format!("{}/{}", remote.namespace, remote.repo))?;
        Some((remote.host, slug))
    }

    fn label(&self) -> &str {
        if self.display_name.is_empty() {
            &self.name
        } else {
            &self.display_name
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Known(KnownRepo),
    Slug(RepoSlug),
}

fn read_repos(db_path: &Path) -> Result<Vec<KnownRepo>, String> {
    let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| error.to_string())?;
    conn.busy_timeout(Duration::from_millis(300))
        .map_err(|error| error.to_string())?;
    let mut statement = conn
        .prepare(
            "SELECT project_id, name, COALESCE(display_name, ''), root_path,
                    COALESCE(remote_url, ''), COALESCE(forge_login, '')
             FROM dcc_repositories WHERE project_id NOT LIKE 'dcc-agent-%'
             ORDER BY created_at",
        )
        .map_err(|error| error.to_string())?;
    let repos = statement
        .query_map([], |row| {
            Ok(KnownRepo {
                project_id: row.get(0)?,
                name: row.get(1)?,
                display_name: row.get(2)?,
                root_path: row.get(3)?,
                remote_url: row.get(4)?,
                forge_login: row.get(5)?,
            })
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    Ok(repos)
}

/// The repository `repo` names.
pub fn pick(repos: &[KnownRepo], repo: Option<&str>) -> Result<Pick, String> {
    let with_remote = |candidate: &&KnownRepo| candidate.slug().is_some();
    let Some(asked) = repo.map(str::trim).filter(|asked| !asked.is_empty()) else {
        return Err("Pass `repo` as owner/name or a DCC project's name.".to_string());
    };
    if let Some(slug) = RepoSlug::parse(asked) {
        let known = repos.iter().find(|known| {
            known.slug().is_some_and(|(_, known)| {
                known.owner.eq_ignore_ascii_case(&slug.owner)
                    && known.name.eq_ignore_ascii_case(&slug.name)
            })
        });
        return Ok(known.cloned().map(Pick::Known).unwrap_or(Pick::Slug(slug)));
    }
    repos
        .iter()
        .filter(|known| {
            known.project_id == asked
                || known.name.eq_ignore_ascii_case(asked)
                || known.display_name.eq_ignore_ascii_case(asked)
        })
        .find(with_remote)
        .cloned()
        .map(Pick::Known)
        .ok_or_else(|| {
            let names: Vec<&str> = repos
                .iter()
                .filter(with_remote)
                .map(KnownRepo::label)
                .collect();
            format!(
                "No DCC project with a GitHub remote is called {asked:?}. Pass owner/name, or one of: {}.",
                names.join(", ")
            )
        })
}

fn is_host(host: &str) -> bool {
    !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
}

/// The account DCC chose for github.com, if any (the CLI's active one else).
fn chosen_login(db_path: &Path, host: &str) -> Option<String> {
    SqliteWorkspaceRepo::open(db_path)
        .ok()?
        .get_forge_login_preference("github", host)
        .ok()
        .flatten()
}

fn known_target(db_path: &Path, known: &KnownRepo) -> Result<GithubTarget, String> {
    let bound = Some(known.forge_login.as_str()).filter(|login| !login.is_empty());
    // The hub's own resolution: the remote it reads and the account it uses.
    if let Ok(Some(context)) = resolve_workspace_forge_context(db_path, &known.root_path, bound) {
        if context.provider != ForgeCliProvider::Github {
            return Err(format!("{} is not on GitHub.", known.label()));
        }
        if let Some(repo) = RepoSlug::parse(&format!("{}/{}", context.namespace, context.repo)) {
            return Ok(GithubTarget {
                host: context.host,
                repo,
                login: context.effective_login,
            });
        }
    }
    let (host, repo) = known
        .slug()
        .ok_or_else(|| format!("{} has no GitHub remote.", known.label()))?;
    if host.contains("gitlab") {
        return Err(format!("{} is not on GitHub.", known.label()));
    }
    let login = bound
        .map(str::to_string)
        .or_else(|| chosen_login(db_path, &host));
    Ok(GithubTarget { host, repo, login })
}

pub fn resolve_target(db_path: &Path, repo: Option<&str>) -> Result<GithubTarget, String> {
    let repos = read_repos(db_path).unwrap_or_default();
    let target = match pick(&repos, repo)? {
        Pick::Known(known) => known_target(db_path, &known)?,
        Pick::Slug(repo) => GithubTarget {
            host: DEFAULT_HOST.to_string(),
            repo,
            login: chosen_login(db_path, DEFAULT_HOST),
        },
    };
    if !is_host(&target.host) {
        return Err(format!("Unexpected GitHub host {:?}.", target.host));
    }
    Ok(target)
}

/// The repositories of `projects` (every project when empty).
fn repos_of(db_path: &Path, projects: &[String]) -> Result<Vec<KnownRepo>, String> {
    let mut repos = read_repos(db_path)?;
    repos.retain(|known| dcc_core::domain::agent_projects::works_in(projects, &known.project_id));
    Ok(repos)
}

/// The repository `repo` names, only when it belongs to one of `projects`
/// (every project when empty): a watch's pull request.
pub fn project_target(
    db_path: &Path,
    repo: &str,
    projects: &[String],
) -> Result<GithubTarget, String> {
    match pick(&repos_of(db_path, projects)?, Some(repo))? {
        Pick::Known(known) => known_target(db_path, &known),
        Pick::Slug(_) => Err(format!(
            "{repo} is not the repository of one of your projects; watch only those."
        )),
    }
}

/// The project `asked` names, with or without a remote: its id, else what
/// `dcc_overview` shows of it (its name, its repository, its folder).
fn named<'a>(repos: &'a [KnownRepo], asked: &str) -> Option<&'a KnownRepo> {
    let asked = asked.trim();
    let is = |text: &str| !text.is_empty() && text.eq_ignore_ascii_case(asked);
    let repository = |known: &KnownRepo| {
        known
            .slug()
            .is_some_and(|(host, slug)| is(&slug.full()) || is(&format!("{host}/{}", slug.full())))
    };
    let folder = |known: &KnownRepo| {
        let name = Path::new(&known.root_path).file_name();
        name.and_then(|name| name.to_str()).is_some_and(is)
    };
    let find = |by: &dyn Fn(&KnownRepo) -> bool| repos.iter().find(|known| by(known));
    find(&|known| known.project_id == asked)
        .or_else(|| find(&|known| is(known.label())))
        .or_else(|| find(&|known| is(&known.name)))
        .or_else(|| find(&repository))
        .or_else(|| find(&folder))
}

/// The project `asked` names among `projects`: its id and its checkout.
pub fn project_checkout(
    db_path: &Path,
    asked: &str,
    projects: &[String],
) -> Result<(String, String), String> {
    let repos = repos_of(db_path, projects)?;
    let Some(known) = named(&repos, asked) else {
        let names: Vec<&str> = repos.iter().map(KnownRepo::label).collect();
        return Err(format!(
            "{asked:?} is not one of your projects: {}.",
            names.join(", ")
        ));
    };
    Ok((known.project_id.clone(), known.root_path.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(project: &str, name: &str, remote: &str) -> KnownRepo {
        KnownRepo {
            project_id: project.into(),
            name: name.into(),
            remote_url: remote.into(),
            ..KnownRepo::default()
        }
    }

    #[test]
    fn a_repository_comes_from_the_slug_or_the_project() {
        let repos = vec![
            known("p1", "Checkout", "git@github.com:Acme/checkout.git"),
            known("p2", "Notes", ""),
            known("p3", "Site", "https://github.com/acme/site"),
        ];
        let slug = |pick: Pick| match pick {
            Pick::Known(known) => known.slug().unwrap().1.full(),
            Pick::Slug(slug) => format!("unknown {}", slug.full()),
        };
        assert_eq!(
            slug(pick(&repos, Some("acme/checkout")).unwrap()),
            "Acme/checkout"
        );
        assert_eq!(
            slug(pick(&repos, Some("other/x")).unwrap()),
            "unknown other/x"
        );
        assert_eq!(slug(pick(&repos, Some("site")).unwrap()), "acme/site");
        assert_eq!(slug(pick(&repos, Some("p1")).unwrap()), "Acme/checkout");
        assert!(pick(&repos, Some("p2")).is_err(), "no remote");
        assert!(pick(&repos, None).is_err());
        let error = pick(&repos, Some("Nope")).unwrap_err();
        assert!(error.contains("Checkout") && !error.contains("Notes"));
        assert!(is_host("github.acme.com") && !is_host("a b"));
    }

    #[test]
    fn a_project_is_named_as_the_overview_shows_it() {
        let at = |project: &str, name: &str, folder: &str| KnownRepo {
            root_path: format!("/home/dev/{folder}"),
            ..known(project, name, "https://github.com/Acme/shop.git")
        };
        let mut repos = vec![
            at("p-1", "copy", "shop-copy"),
            at("p-2", "Shop", "shop-web"),
        ];
        repos[1].display_name = "Loja".into();
        repos.push(known("p-3", "Notes", ""));
        let found = |asked: &str| named(&repos, asked).map(|known| known.project_id.as_str());
        for asked in ["p-2", "loja", " Shop ", "shop-web"] {
            assert_eq!(found(asked), Some("p-2"), "{asked}");
        }
        assert_eq!(found("notes"), Some("p-3"), "no remote is needed");
        assert_eq!((found("other"), found("")), (None, None));
        // Two checkouts of one repository: only the agent's are looked at.
        for asked in ["acme/shop", "github.com/acme/shop"] {
            let theirs = named(&repos[1..], asked).map(|known| known.project_id.as_str());
            assert_eq!(theirs, Some("p-2"), "{asked}");
        }
    }
}
