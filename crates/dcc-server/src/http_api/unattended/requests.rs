//! The reviews this computer's agents asked for from their conversations
//! (`dcc_review_pull_request`): each is taken once, before it runs.

use std::sync::Arc;

use chrono::Utc;
use dcc_infra::db::SqliteSessionRepo;

use super::super::HttpBackend;
use super::{review, Unattended};
use crate::agent_reviews::{AgentReview, Ended};

pub(super) async fn run(backend: &Arc<HttpBackend>, state: &Arc<Unattended>) {
    let db_path = backend.workspace.db_path.clone();
    let waiting = tokio::task::spawn_blocking(move || {
        SqliteSessionRepo::open_read_only(&db_path)
            .and_then(|repo| repo.waiting_pr_review_requests())
    })
    .await;
    let Ok(Ok(waiting)) = waiting else {
        return;
    };
    for request in waiting {
        match backend.sessions.take_pr_review_request(&request.id) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(error) => {
                eprintln!("[DCC][unattended] review request {}: {error}", request.id);
                continue;
            }
        }
        // An agent deleted meanwhile asks nothing.
        let Ok(Some(agent)) = backend.sessions.resident_agent(&request.agent_id) else {
            continue;
        };
        let review = AgentReview {
            url: request.url,
            number: request.number as u32,
            agent_id: agent.id.clone(),
            repository: request.repository,
            ..AgentReview::default()
        };
        match review::checkout_of(backend, &review.repository).await {
            Some(checkout) => review::start(backend, state, agent, checkout, review),
            None => {
                let now = Utc::now();
                let missing = format!("{} is not a project of this computer", review.repository);
                let url = review.url.clone();
                state.reviews(|reviews| {
                    let review = AgentReview {
                        started_at: now.to_rfc3339(),
                        ..review
                    };
                    if reviews.start(review, now) {
                        reviews.end(&url, Ended::Failed(missing), now);
                    }
                });
            }
        }
    }
}
