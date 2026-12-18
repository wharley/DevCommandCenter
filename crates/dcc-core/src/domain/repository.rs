use serde::{Deserialize, Serialize};
use specta::Type;

use super::project::ProjectId;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
pub struct RepositoryId(pub String);

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Repository {
    pub id: RepositoryId,
    pub project_id: ProjectId,
    pub name: String,
    /// Optional user-facing project name. The technical repository name stays
    /// stable so re-discovery never overwrites the user's chosen identity.
    pub display_name: Option<String>,
    /// Optional visual identity selected from DCC's controlled icon catalog.
    pub icon: Option<String>,
    /// Optional visual identity selected from DCC's controlled color palette.
    pub color: Option<String>,
    /// Optional project logo the person uploaded: a small PNG data URI. Shown
    /// when `icon` is `"logo"`.
    #[serde(default)]
    pub logo: Option<String>,
    /// When present, this project is promoted ahead of unpinned projects in the sidebar.
    pub pinned_at: Option<String>,
    pub root_path: String,
    pub base_branch: String,
    pub remote: Option<String>,
    pub remote_url: Option<String>,
    pub forge_provider: Option<String>,
    pub forge_login: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// `repositoryDisplayName`: the name the person gave, else the repository's,
/// else the folder's.
pub fn repository_display_name(repository: &Repository) -> String {
    repository
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .or_else(|| Some(repository.name.trim().to_string()).filter(|name| !name.is_empty()))
        .or_else(|| path_leaf(&repository.root_path))
        .unwrap_or_else(|| "Project".to_string())
}

/// The last segment of a path, either separator.
pub fn path_leaf(path: &str) -> Option<String> {
    path.trim()
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .map(str::to_string)
}

/// `owner/name` of a GitHub remote, lowercased (`git@github.com:Acme/App.git`
/// → `acme/app`); other forges and malformed remotes give none.
pub fn github_slug(remote_url: &str) -> Option<String> {
    let (_, rest) = remote_url.trim().split_once("github.com")?;
    let rest = rest.trim_start_matches([':', '/']).trim_end_matches('/');
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    let mut parts = rest.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    (!owner.is_empty() && !name.is_empty() && parts.next().is_none())
        .then(|| format!("{owner}/{name}").to_lowercase())
}

/// The same repository wherever it is cloned: `host/owner/name` of its
/// remote, lowercased, with no user, port, scheme or `.git`
/// (`git@github.com:Acme/App.git` and `https://github.com/acme/app` →
/// `github.com/acme/app`), as T3 groups projects by their remote.
pub fn remote_key(remote_url: &str) -> Option<String> {
    let url = remote_url.trim().trim_end_matches('/');
    let url = url.strip_suffix(".git").unwrap_or(url);
    let (host, path) = match url.split_once("://") {
        Some((_, rest)) => rest.split_once('/')?,
        // `user@host:owner/name`
        None => url.split_once(':')?,
    };
    let host = host.rsplit('@').next()?;
    let host = host.split(':').next()?;
    let path = path.trim_matches('/');
    (!host.is_empty() && path.contains('/') && !path.contains("//"))
        .then(|| format!("{host}/{path}").to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_repository_has_one_key_wherever_it_is_cloned() {
        for (url, key) in [
            ("git@github.com:Acme/App.git", Some("github.com/acme/app")),
            ("https://github.com/acme/app", Some("github.com/acme/app")),
            ("https://user@github.com/acme/app.git/", Some("github.com/acme/app")),
            ("ssh://git@github.com:22/acme/app.git", Some("github.com/acme/app")),
            ("git@gitlab.com:group/sub/app.git", Some("gitlab.com/group/sub/app")),
            ("https://github.com/acme", None),
            ("", None),
        ] {
            assert_eq!(remote_key(url).as_deref(), key, "{url}");
        }
    }

    #[test]
    fn a_github_remote_names_its_repository() {
        for (remote, slug) in [
            ("git@github.com:Acme/App.git", Some("acme/app")),
            ("https://github.com/acme/app", Some("acme/app")),
            ("https://github.com/acme/app.git/", Some("acme/app")),
            ("ssh://git@github.com/acme/app.git", Some("acme/app")),
            ("https://gitlab.com/acme/app.git", None),
            ("https://github.com/acme", None),
        ] {
            assert_eq!(github_slug(remote).as_deref(), slug, "{remote}");
        }
    }
}
