//! What was said on a pull request before this review, for the reviewer's
//! folder: every review's text, whoever wrote it, and the conversations
//! others opened. The person's own threads go in the request (`follow_up`).

use std::hash::{Hash, Hasher};

use super::hub::{Actor, Detail};
use super::since::is_root;

const MAX_REVIEWS: usize = 12;
const MAX_THREADS: usize = 40;
const MAX_ENTRY: usize = 4_000;

fn name(author: Option<&Actor>) -> &str {
    author.map_or("unknown", |actor| actor.login.as_str())
}

fn cut(text: &str) -> String {
    let text = text.trim();
    let mut short: String = text.chars().take(MAX_ENTRY).collect();
    if short.len() < text.len() {
        short.push_str("\n…[truncated]");
    }
    short
}

/// The reviews and the open conversations, as Markdown; empty when nobody
/// reviewed it.
pub fn said(detail: &Detail) -> String {
    let mut text = String::new();
    // GitHub makes an empty review of each reply to a conversation.
    let written: Vec<_> = detail
        .reviews
        .iter()
        .filter(|review| !review.body.trim().is_empty() || review.state != "COMMENTED")
        .collect();
    for review in written
        .iter()
        .skip(written.len().saturating_sub(MAX_REVIEWS))
    {
        text.push_str(&format!(
            "\n\n## @{}, {}, {}\n\n{}",
            name(review.author.as_ref()),
            review.state,
            review.submitted_at.as_deref().unwrap_or("?"),
            cut(&review.body)
        ));
    }
    let open: Vec<_> = detail
        .inline_comments
        .iter()
        .filter(|comment| comment.resolved != Some(true) && is_root(comment, detail))
        .take(MAX_THREADS)
        .collect();
    if !open.is_empty() {
        text.push_str("\n\n# Conversations nobody resolved");
    }
    for root in open {
        let line = root
            .line
            .map_or_else(|| "?".to_string(), |line| line.to_string());
        text.push_str(&format!(
            "\n\n## {}:{line}, @{}\n\n{}",
            root.path,
            name(root.author.as_ref()),
            cut(&root.body)
        ));
    }
    if text.is_empty() {
        return text;
    }
    format!("# Reviews on the pull request, oldest first{text}\n")
}

/// Changes when anyone but `login` says something, or `rules` change. The
/// person's own reviews are left out: sending one is not news to it. An
/// edited comment is not either (bots rewrite theirs all the time).
pub fn talk(detail: &Detail, login: Option<&str>, rules: &str) -> String {
    let other = |author: &Option<Actor>| {
        !author
            .as_ref()
            .is_some_and(|actor| login.is_some_and(|login| actor.login.eq_ignore_ascii_case(login)))
    };
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    rules.hash(&mut hasher);
    detail.body.hash(&mut hasher);
    for review in detail.reviews.iter().filter(|review| other(&review.author)) {
        review.submitted_at.hash(&mut hasher);
    }
    for comment in detail
        .comments
        .iter()
        .filter(|comment| other(&comment.author))
    {
        comment.id.hash(&mut hasher);
    }
    for comment in &detail.inline_comments {
        if other(&comment.author) {
            comment.id.hash(&mut hasher);
        }
    }
    format!("{:016x}", hasher.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::pr_review::code::InlineComment;
    use crate::domain::pr_review::hub::Review;

    fn by(login: &str) -> Option<Actor> {
        Some(Actor {
            login: login.into(),
            ..Default::default()
        })
    }

    #[test]
    fn everyones_reviews_reach_the_next_round_and_only_others_are_news() {
        let review = |login: &str, state: &str, body: &str| Review {
            author: by(login),
            state: state.into(),
            submitted_at: Some(format!("{login}-{body}")),
            body: body.into(),
        };
        let mut detail = Detail {
            reviews: vec![
                review("bot", "APPROVED", ""),
                review("me", "COMMENTED", "Falta conferir o papel"),
                review("me", "COMMENTED", ""),
            ],
            ..Default::default()
        };
        detail.inline_comments = vec![InlineComment {
            id: "c1".into(),
            path: "src/a.rs".into(),
            line: Some(4),
            author: by("ana"),
            body: "abre tudo".into(),
            ..Default::default()
        }];
        let text = said(&detail);
        assert!(text.contains("## @bot, APPROVED"));
        assert!(text.contains("Falta conferir o papel"));
        assert_eq!(text.matches("## @me").count(), 1);
        assert!(text.contains("## src/a.rs:4, @ana\n\nabre tudo"));
        assert_eq!(said(&Detail::default()), "");

        let before = talk(&detail, Some("Me"), "");
        detail.reviews.push(review("me", "APPROVED", "ok"));
        assert_eq!(talk(&detail, Some("Me"), ""), before);
        assert_ne!(talk(&detail, Some("Me"), "a rule"), before);
        detail.reviews.push(review("bot", "APPROVED", "again"));
        assert_ne!(talk(&detail, Some("Me"), ""), before);
    }
}
