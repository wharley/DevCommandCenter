//! A pull request's code tab (`PullRequestCodeReview`): its files with the
//! patches, the conversations on lines, what the forge lets the person do,
//! the patch read into rows (`parseUnifiedDiff`), the comments the person
//! drafts, and the calls that send the review, reply to a conversation and
//! resolve it.

use serde_json::{Value, json};

use super::desktop_api::{ApiError, DesktopApi};
use super::pr_hub::Item;
use super::task_place::TaskPlace;

pub use dcc_core::domain::pr_review::checkout::PullRequestToRead;
pub use dcc_core::domain::pr_review::code::*;

/// The desktop gives the reviewer's turn five minutes
/// (`run_ephemeral_read_only_turn`); a little more, so its own answer — or
/// its own "took too long" — arrives instead of the app giving up first.
const REVIEW_WAIT: std::time::Duration = std::time::Duration::from_secs(330);

/// The same for a whole review, which reads the pull request in a folder of
/// its own: fetching it, fifteen minutes, and the shorter run that may come after.
const WHOLE_REVIEW_WAIT: std::time::Duration = std::time::Duration::from_secs(1_500);

/// `RunPullRequestReviewAgentInput`
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentRun {
    pub working_directory: String,
    pub provider_id: String,
    pub model: Option<String>,
    pub provider_runtime: Option<dcc_core::ports::provider::ProviderRuntimeConfig>,
    pub prompt: String,
    /// The reviewer itself: its method and extra instructions lead the prompt.
    pub agent_id: Option<String>,
    pub effort: Option<String>,
    /// The whole review: the pull request the desktop puts in a folder for
    /// it. `prompt` is what it falls back to.
    pub pull_request: Option<PullRequestToRead>,
}

impl DesktopApi {
    /// `pullRequestHubSubmitReview`
    pub fn pr_hub_submit_review(
        &self,
        item: &Item,
        body: Option<&str>,
        event: ReviewEvent,
        comments: &[DraftComment],
    ) -> Result<SubmitResult, ApiError> {
        let (api, root) = self.of_item(item);
        let value = api.post(
            "/api/v1/pull-request-hub/submit-review",
            &json!({
                "repositoryRoot": root,
                "number": item.number,
                "body": body,
                "event": event.key(),
                "comments": comments,
                "forgeLogin": item.forge_login,
            }),
        )?;
        serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
    }

    /// `pullRequestHubReplyThread`: on the conversation's first comment.
    pub fn pr_hub_reply_thread(
        &self,
        item: &Item,
        comment_id: &str,
        thread_id: &str,
        body: &str,
    ) -> Result<(), ApiError> {
        let (api, root) = self.of_item(item);
        api.post(
            "/api/v1/pull-request-hub/reply-thread",
            &json!({
                "repositoryRoot": root,
                "number": item.number,
                "commentId": comment_id,
                "threadId": thread_id,
                "body": body,
                "forgeLogin": item.forge_login,
            }),
        )
        .map(|_: Value| ())
    }

    /// `runPullRequestReviewAgent`: as long as the reviewer's turn takes (a
    /// whole pull request can take minutes).
    pub fn pr_review_agent(&self, run: &AgentRun) -> Result<String, ApiError> {
        let (api, root) = TaskPlace::reach(&run.working_directory, Some(self.clone()))?;
        let value = api.request_waiting(
            "POST",
            "/api/v1/pull-request-hub/review-agent",
            Some(&json!({
                "workingDirectory": root,
                "providerId": run.provider_id,
                "model": run.model,
                "providerRuntime": run.provider_runtime,
                "prompt": run.prompt,
                "agentId": run.agent_id,
                "effort": run.effort,
                "pullRequest": run.pull_request,
            })),
            match run.pull_request {
                Some(_) => WHOLE_REVIEW_WAIT,
                None => REVIEW_WAIT,
            },
        )?;
        Ok(value
            .get("response")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string())
    }

    /// `pullRequestHubResolveThread`
    pub fn pr_hub_resolve_thread(
        &self,
        item: &Item,
        thread_id: &str,
        resolved: bool,
    ) -> Result<(), ApiError> {
        let (api, root) = self.of_item(item);
        api.post(
            "/api/v1/pull-request-hub/resolve-thread",
            &json!({
                "repositoryRoot": root,
                "number": item.number,
                "threadId": thread_id,
                "resolved": resolved,
                "forgeLogin": item.forge_login,
            }),
        )
        .map(|_: Value| ())
    }
}
