//! "Só consultar": a repository cloned only to be read and asked about.
//! Its folder belongs to DCC (`~/.dcc/consultas/<owner>/<repo>`), so the
//! person never picks one, cloning it again refreshes it, and removing the
//! project removes the folder too. Nothing else marks a project as a
//! consultation: the folder's place is the mark.

use std::path::{Component, Path, PathBuf};

/// `~/.dcc/consultas`
pub fn consults_dir(home: &Path) -> PathBuf {
    home.join(".dcc").join("consultas")
}

/// The folder a repository URL is cloned into, or `None` when the URL does
/// not name an `owner/repo`.
pub fn consult_root(home: &Path, repository_url: &str) -> Option<PathBuf> {
    let (owner, repo) = owner_and_repo(repository_url)?;
    Some(consults_dir(home).join(owner).join(repo))
}

/// Whether `root` is a consultation folder: exactly `<owner>/<repo>` under
/// `~/.dcc/consultas`, with no `..` or other way out of it.
pub fn is_consult_root(home: &Path, root: &Path) -> bool {
    let Ok(rest) = root.strip_prefix(consults_dir(home)) else {
        return false;
    };
    let parts = rest.components().collect::<Vec<_>>();
    parts.len() == 2
        && parts.iter().all(|part| match part {
            Component::Normal(name) => name.to_str().is_some_and(safe_segment),
            _ => false,
        })
}

/// The last two path segments of an https, ssh or scp-style Git URL
/// (`git@host:owner/repo.git`); a GitLab subgroup keeps only its last one.
fn owner_and_repo(url: &str) -> Option<(String, String)> {
    let url = url.trim().trim_end_matches('/');
    let path = match url.split_once("://") {
        Some((_, rest)) => rest.split_once('/')?.1,
        None => url.split_once(':')?.1,
    };
    let path = path.split(['?', '#']).next()?.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let mut segments = path.rsplit('/').filter(|segment| !segment.is_empty());
    let repo = segments.next()?;
    let owner = segments.next()?;
    (safe_segment(owner) && safe_segment(repo)).then(|| (owner.to_string(), repo.to_string()))
}

fn safe_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> PathBuf {
        PathBuf::from("/Users/me")
    }

    #[test]
    fn the_folder_comes_from_the_url() {
        let expected = PathBuf::from("/Users/me/.dcc/consultas/acme/api");
        for url in [
            "https://github.com/acme/api",
            "https://github.com/acme/api.git",
            "https://github.com/acme/api/",
            "git@github.com:acme/api.git",
            "ssh://git@github.com/acme/api.git",
            "https://gitlab.com/group/sub/acme/api.git",
        ] {
            assert_eq!(consult_root(&home(), url), Some(expected.clone()), "{url}");
        }
    }

    #[test]
    fn a_url_without_owner_and_repo_has_no_folder() {
        for url in [
            "",
            "https://github.com/acme",
            "https://github.com/",
            "not a url",
            "https://github.com/acme/..",
            "https://github.com/acme/re po",
        ] {
            assert_eq!(consult_root(&home(), url), None, "{url}");
        }
    }

    #[test]
    fn only_owner_and_repo_under_consultas_is_a_consultation() {
        let home = home();
        assert!(is_consult_root(
            &home,
            Path::new("/Users/me/.dcc/consultas/acme/api")
        ));
        for root in [
            "/Users/me/.dcc/consultas",
            "/Users/me/.dcc/consultas/acme",
            "/Users/me/.dcc/consultas/acme/api/src",
            "/Users/me/.dcc/consultas/acme/../api",
            "/Users/me/projetos/api",
            "/Users/other/.dcc/consultas/acme/api",
        ] {
            assert!(!is_consult_root(&home, Path::new(root)), "{root}");
        }
    }
}
