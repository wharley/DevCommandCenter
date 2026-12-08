//! "Abrir no GitHub": a commit's page on the project's forge.

use dcc_core::domain::forge::ForgeCliProvider;

use super::is_object_name;
use crate::forge::remote::{resolve_workspace_forge_target, ParsedRemote};

/// The commit's page, when the checkout's remote is on GitHub or GitLab.
pub fn commit_web_url(root: &str, sha: &str) -> Option<String> {
    if !is_object_name(sha) {
        return None;
    }
    let target = resolve_workspace_forge_target(root).ok()??;
    Some(page(&target.remote, target.provider, sha))
}

fn page(remote: &ParsedRemote, provider: ForgeCliProvider, sha: &str) -> String {
    // An ssh remote's port is not the site's.
    let host = remote.host.split(':').next().unwrap_or(&remote.host);
    let base = format!("https://{host}/{}/{}", remote.namespace, remote.repo);
    match provider {
        ForgeCliProvider::Github => format!("{base}/commit/{sha}"),
        ForgeCliProvider::Gitlab => format!("{base}/-/commit/{sha}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forge::remote::parse_remote;

    #[test]
    fn the_page_follows_the_forge() {
        let remote = parse_remote("git@github.com:zedy/app.git").unwrap();
        assert_eq!(
            page(&remote, ForgeCliProvider::Github, "abc1234"),
            "https://github.com/zedy/app/commit/abc1234"
        );
        let remote = parse_remote("ssh://git@gitlab.com:22/group/sub/app.git").unwrap();
        assert_eq!(
            page(&remote, ForgeCliProvider::Gitlab, "abc1234"),
            "https://gitlab.com/group/sub/app/-/commit/abc1234"
        );
    }
}
