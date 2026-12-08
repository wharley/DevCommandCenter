//! A commit author's picture, by e-mail, for the session: the GitHub
//! `noreply` address gives it with no call; otherwise one commit of that
//! author is asked once (`gh api graphql`). Until it comes, or off GitHub,
//! the views draw the initial.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{App, Context, Global, Image};

#[derive(Default)]
struct Authors(HashMap<String, Option<String>>);

impl Global for Authors {}

/// The picture of `email`, the author of `sha` in the checkout at `root`.
pub fn author_avatar<V: 'static>(
    root: &str,
    email: &str,
    sha: &str,
    cx: &mut Context<V>,
) -> Option<Arc<Image>> {
    let email = email.trim().to_ascii_lowercase();
    if email.is_empty() {
        return None;
    }
    if let Some(url) = dcc_infra::git_history::noreply_avatar(&email) {
        return crate::data::avatar::avatar(Some(&url), cx);
    }
    // `None` inside: asked, and still coming or there is none.
    if let Some(known) = cx.default_global::<Authors>().0.get(&email).cloned() {
        return crate::data::avatar::avatar(known.as_deref(), cx);
    }
    cx.global_mut::<Authors>().0.insert(email.clone(), None);
    let (root, sha) = (root.to_string(), sha.to_string());
    cx.spawn(async move |this, cx| {
        let wanted = sha.clone();
        let found = cx
            .background_executor()
            .spawn(async move {
                dcc_infra::git_history::commit_avatars(&root, &[wanted]).unwrap_or_default()
            })
            .await;
        let Some(url) = found.get(&sha).cloned() else {
            return;
        };
        cx.update(|cx: &mut App| {
            cx.default_global::<Authors>().0.insert(email, Some(url));
        });
        let _ = this.update(cx, |_, cx| cx.notify());
    })
    .detach();
    None
}
