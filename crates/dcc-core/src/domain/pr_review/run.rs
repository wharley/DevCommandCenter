//! Where a review of a pull request runs and on what: the person's checkout
//! of its repository, the hub's item for it and the Reviewer's own provider,
//! model and effort. One rule for the app's window and for the server of a
//! computer without one.

use crate::domain::agent_run::clamp_effort;
use crate::domain::provider::ProviderDescriptor;
use crate::domain::repository::{github_slug, Repository};

use super::hub::{Actor, Item};

/// A checkout of a pull request's repository: its root, its forge login
/// and its project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkout {
    pub root: String,
    pub login: Option<String>,
    pub project_id: String,
}

/// The person's checkout of `repository` (`owner/name`); the first one added
/// when there are several.
pub fn pick_repository(repositories: &[Repository], repository: &str) -> Option<Checkout> {
    let wanted = repository.to_lowercase();
    repositories
        .iter()
        .filter(|candidate| {
            candidate
                .remote_url
                .as_deref()
                .and_then(github_slug)
                .as_deref()
                == Some(wanted.as_str())
        })
        .min_by(|left, right| left.created_at.cmp(&right.created_at))
        .map(|found| Checkout {
            root: found.root_path.clone(),
            login: found.forge_login.clone(),
            project_id: found.project_id.0.clone(),
        })
}

/// A pull request as the search names it.
#[derive(Clone, Copy, Debug)]
pub struct Found<'a> {
    pub url: &'a str,
    pub number: u32,
    /// `owner/name`
    pub repository: &'a str,
    pub title: &'a str,
    pub author: Option<&'a str>,
}

/// The host of a pull request's URL (`github.com`).
fn url_host(url: &str) -> Option<&str> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split('/').next().filter(|host| !host.is_empty())
}

/// The hub's item for a pull request of the search, with the same id the
/// hub gives it (`github:<host>:<repository root>:<number>`), so its review
/// lands there.
pub fn hub_item(pr: Found, root: &str, login: Option<String>) -> Option<Item> {
    let host = url_host(pr.url)?;
    let name = pr.repository.rsplit('/').next().unwrap_or(pr.repository);
    Some(Item {
        id: format!("github:{host}:{root}:{}", pr.number),
        provider: "github".to_string(),
        repository_name: name.to_string(),
        repository_root: root.to_string(),
        forge_login: login,
        number: pr.number,
        title: pr.title.to_string(),
        url: pr.url.to_string(),
        author: pr.author.map(|login| Actor {
            login: login.to_string(),
            ..Actor::default()
        }),
        ..Item::default()
    })
}

/// What a review runs on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewPick {
    pub provider_id: String,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// The Reviewer's own provider, model and effort (`own`), else what the
/// composer has picked (`picked`), else the first that can review.
pub fn review_pick(
    own: (Option<&str>, Option<&str>, Option<&str>),
    providers: &[ProviderDescriptor],
    picked: (Option<&str>, Option<&str>),
) -> Option<ReviewPick> {
    let usable: Vec<&ProviderDescriptor> = providers
        .iter()
        .filter(|provider| provider.capabilities.supports_read_only_delegation)
        .collect();
    let find = |id: Option<&str>| {
        usable
            .iter()
            .find(|provider| Some(provider.id.0.as_str()) == id)
            .copied()
    };
    let provider = find(own.0)
        .or_else(|| find(picked.0))
        .or_else(|| usable.first().copied())?;
    let id = provider.id.0.as_str();
    let is_own = own.0 == Some(id);
    let wanted = if is_own {
        own.1
    } else if picked.0 == Some(id) {
        picked.1
    } else {
        None
    };
    let model = provider
        .models
        .iter()
        .find(|model| Some(model.id.as_str()) == wanted)
        .or_else(|| provider.models.iter().find(|model| model.recommended))
        .or_else(|| provider.models.first());
    let effort = own.2.filter(|_| is_own).and_then(|effort| {
        let levels = &model?.effort_levels;
        (!levels.is_empty()).then(|| clamp_effort(effort, levels))
    });
    Some(ReviewPick {
        provider_id: id.to_string(),
        model: model.map(|model| model.id.clone()),
        effort,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pull_request_finds_the_persons_checkout_and_the_hubs_id() {
        let repository =
            |root: &str, login: Option<&str>, remote: Option<&str>, at: &str| Repository {
                id: crate::domain::repository::RepositoryId(root.into()),
                project_id: crate::domain::project::ProjectId("p".into()),
                name: "app".into(),
                display_name: None,
                icon: None,
                color: None,
                logo: None,
                pinned_at: None,
                root_path: root.into(),
                base_branch: "main".into(),
                remote: None,
                remote_url: remote.map(str::to_string),
                forge_provider: None,
                forge_login: login.map(str::to_string),
                created_at: at.into(),
                updated_at: at.into(),
            };
        let repositories = [
            repository("/w/app-2", None, Some("git@github.com:acme/app.git"), "2"),
            repository("/home", None, None, "0"),
            repository(
                "/w/app",
                Some("me"),
                Some("git@github.com:acme/app.git"),
                "1",
            ),
        ];
        assert_eq!(
            pick_repository(&repositories, "Acme/App"),
            Some(Checkout {
                root: "/w/app".to_string(),
                login: Some("me".to_string()),
                project_id: "p".to_string(),
            })
        );
        assert_eq!(pick_repository(&repositories, "acme/other"), None);

        let pr = Found {
            url: "https://github.com/acme/app/pull/1014",
            number: 1014,
            repository: "acme/app",
            title: "perf: cache",
            author: Some("ana"),
        };
        let item = hub_item(pr, "/w/app", Some("me".into())).unwrap();
        assert_eq!(item.id, "github:github.com:/w/app:1014");
        assert_eq!(item.repository_name, "app");
        assert_eq!(item.author.unwrap().login, "ana");
    }
}
