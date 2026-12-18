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

/// The picture of `email`, the author of `sha` in the task's checkout.
pub fn author_avatar<V: 'static>(
    place: &crate::data::task_place::TaskPlace,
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
    let (place, sha) = (place.clone(), sha.to_string());
    cx.spawn(async move |this, cx| {
        let wanted = sha.clone();
        let found = cx
            .background_executor()
            .spawn(async move { crate::data::task_git::avatars(&place, &[wanted]) })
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
