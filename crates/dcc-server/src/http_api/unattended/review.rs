//! The Reviewer's review of a pull request, run by the server: the hub's
//! own ("Gerar revisão"), started by a trigger or asked by an agent. Its
//! answer is kept (`agent_reviews`) for the paired computer to show, and
//! goes to the forge only where the person granted that.
//!
//! Each one runs by itself, so one that hangs holds no other; it is written
//! down before it starts, and one a restart cut short starts again, once.

use std::sync::Arc;

use chrono::Utc;
use dcc_core::domain::agent::{ResidentAgent, REVIEWER_PRESET};
use dcc_core::domain::agent_run::agent_run_runtime;
use dcc_core::domain::pr_review::agent::review_prompt;
use dcc_core::domain::pr_review::checkout::PullRequestToRead;
use dcc_core::domain::pr_review::hub::{Detail, Item};
use dcc_core::domain::pr_review::run::{self, pick_repository, Checkout, Found, ReviewPick};
use dcc_core::domain::pr_review::send::{
    prepare, reviewed_since, sent_prompt, settled, NotSent, ReviewSend, SentReview,
};
use dcc_core::domain::provider::{HealthStatus, ProviderDescriptor};
use dcc_core::ports::RepositoryRepo;
use dcc_infra::db::SqliteWorkspaceRepo;
use dcc_tauri::agent_triggers::Trigger;
use dcc_tauri::commands::forge_commands::{
    self, PullRequestHubDetailInput, PullRequestHubSubmitReviewInput,
};
use dcc_tauri::commands::pr_hub_since::PullRequestHubReviewed;
use dcc_tauri::commands::session_commands::{
    run_pull_request_review_agent_with_state, RunPullRequestReviewAgentInput,
};
use serde_json::json;

use super::super::agent_clock::with_triggers;
use super::super::HttpBackend;
use super::told::{may_hear, tell};
use super::Unattended;
use crate::agent_reviews::{AgentReview, Ended, ReviewStatus};

/// The person's checkout of `repository` on this computer.
pub(super) async fn checkout_of(backend: &HttpBackend, repository: &str) -> Option<Checkout> {
    let repo = SqliteWorkspaceRepo::open(&backend.workspace.db_path).ok()?;
    pick_repository(&repo.list_repositories().await.ok()?, repository)
}

/// Reviewed pull requests of the search that moved since.
pub(super) async fn updated(
    backend: &Arc<HttpBackend>,
    state: &Arc<Unattended>,
    reviewed: &[PullRequestHubReviewed],
) {
    let news = state.marks(|marks| marks.news(reviewed));
    let asked = news
        .into_iter()
        .map(|pr| AgentReview {
            url: pr.url,
            number: pr.number,
            repository: pr.repository,
            title: pr.title,
            author: pr.author,
            ..AgentReview::default()
        })
        .collect();
    by_trigger(backend, state, Trigger::PrUpdated, asked).await;
}

/// The Reviewer reviews each of `asked` that its trigger, its ceilings, its
/// projects and this computer's checkouts allow, and that no other
/// computer's Reviewer took over.
pub(super) async fn by_trigger(
    backend: &Arc<HttpBackend>,
    state: &Arc<Unattended>,
    trigger: Trigger,
    asked: Vec<AgentReview>,
) {
    if asked.is_empty() {
        return;
    }
    let reviewer = match super::super::ci_failing::watching(backend, trigger).await {
        Ok(agents) => agents
            .into_iter()
            .find(|agent| agent.preset.as_deref() == Some(REVIEWER_PRESET)),
        Err(error) => return eprintln!("[DCC][unattended] agents unreadable: {error}"),
    };
    let Some(reviewer) = reviewer else {
        return;
    };
    for review in asked {
        let Some(checkout) = checkout_of(backend, &review.repository)
            .await
            .filter(|checkout| reviewer.works_in(&checkout.project_id))
        else {
            continue;
        };
        let now = Utc::now();
        let allowed = with_triggers(backend, |triggers| {
            let mine = !triggers.is_handed_over(&reviewer.id, trigger, &review.repository);
            let allowed = mine
                && triggers
                    .check(&reviewer.id, trigger, &review.url, now)
                    .is_ok();
            if allowed {
                triggers.record(&reviewer.id, trigger, &review.url, now);
            }
            allowed
        });
        if allowed != Some(true) {
            continue;
        }
        let review = AgentReview {
            agent_id: reviewer.id.clone(),
            trigger: Some(trigger),
            ..review
        };
        start(backend, state, reviewer.clone(), checkout, review);
    }
}

/// Writes the review down and runs it apart from the others.
pub(super) fn start(
    backend: &Arc<HttpBackend>,
    state: &Arc<Unattended>,
    agent: ResidentAgent,
    checkout: Checkout,
    mut review: AgentReview,
) {
    let now = Utc::now();
    review.status = ReviewStatus::Running;
    review.started_at = now.to_rfc3339();
    let url = review.url.clone();
    // Already under review: that one's result answers this too.
    if !state.reviews(|reviews| reviews.start(review.clone(), now)) {
        return;
    }
    let (backend, state) = (backend.clone(), state.clone());
    crate::runtime::spawn(async move {
        let ended = run(&backend, &state, &agent, &checkout, &review).await;
        let sent = match &ended {
            Ended::Written {
                sent: Some(Ok(sent)),
                ..
            } => Some(sent.clone()),
            _ => None,
        };
        state.reviews(|reviews| reviews.end(&url, ended, Utc::now()));
        // Whoever asked for it through a connector is answered; one a
        // trigger started has nobody waiting.
        let Some(sent) = sent.filter(|_| review.trigger.is_none()) else {
            return;
        };
        if may_hear(&backend, &agent.id) {
            let name = review.repository.rsplit('/').next().unwrap_or_default();
            let label = format!("{name}#{}", review.number);
            tell(&backend, &agent.id, sent_prompt(&label, &url, &sent)).await;
        }
    });
}

/// The reviews a restart cut short, again; one cut short twice is told as
/// failed instead.
pub(super) async fn resume(backend: &Arc<HttpBackend>, state: &Arc<Unattended>) {
    for mut review in state.reviews(|reviews| reviews.running()) {
        let now = Utc::now();
        let agent = backend
            .sessions
            .resident_agent(&review.agent_id)
            .ok()
            .flatten();
        let checkout = checkout_of(backend, &review.repository).await;
        let (Some(agent), Some(checkout), false) = (agent, checkout, review.resumed) else {
            let cut = "DCC restarted while the review was running".to_string();
            state.reviews(|reviews| reviews.end(&review.url, Ended::Failed(cut), now));
            continue;
        };
        state.reviews(|reviews| reviews.forget(&review.url, now));
        review.resumed = true;
        start(backend, state, agent, checkout, review);
    }
}

/// The pull request as the hub reads it.
async fn detail(backend: &HttpBackend, item: &Item, code: bool) -> Result<Detail, String> {
    let read = forge_commands::pull_request_hub_detail_with_state(
        &backend.workspace,
        PullRequestHubDetailInput {
            repository_root: item.repository_root.clone(),
            number: item.number,
            forge_login: item.forge_login.clone(),
            include_code: Some(code),
        },
    )
    .await?;
    serde_json::to_value(read)
        .and_then(serde_json::from_value)
        .map_err(|error| error.to_string())
}

/// What the agent runs on: its own, else the first that can.
fn pick(agent: &ResidentAgent, providers: &[ProviderDescriptor]) -> Option<ReviewPick> {
    let ready: Vec<ProviderDescriptor> = providers
        .iter()
        .filter(|provider| {
            provider.enabled && !matches!(provider.health, HealthStatus::Unhealthy { .. })
        })
        .cloned()
        .collect();
    let own = (
        agent.provider_id.as_deref(),
        agent.model.as_deref(),
        agent.effort.as_deref(),
    );
    run::review_pick(own, &ready, (None, None))
}

async fn run(
    backend: &HttpBackend,
    state: &Unattended,
    agent: &ResidentAgent,
    checkout: &Checkout,
    review: &AgentReview,
) -> Ended {
    let found = Found {
        url: &review.url,
        number: review.number,
        repository: &review.repository,
        title: &review.title,
        author: review.author.as_deref(),
    };
    let Some(item) = run::hub_item(found, &checkout.root, checkout.login.clone()) else {
        return Ended::Failed("the pull request's link could not be read".to_string());
    };
    let started = Utc::now();
    // Read at the moment of reviewing: the request may be older than the
    // merge.
    let read = match detail(backend, &item, true).await {
        Ok(read) if read.settled() => return Ended::Dropped,
        Ok(read) => read,
        Err(error) => return Ended::Failed(error),
    };
    let item = read.named(item);
    state.reviews(|reviews| reviews.named(&review.url, &item.title, Utc::now()));
    // Whose reviews are the person's own: the project's account, else the
    // one the search is made with.
    let reader = Item {
        forge_login: item.forge_login.clone().or_else(|| state.viewer()),
        ..item.clone()
    };
    let response = match answer(backend, agent, checkout, &reader, &read).await {
        Ok(response) => response,
        Err(error) => return Ended::Failed(error),
    };
    // As the person set it by now, not when the review began.
    let send = with_triggers(backend, |triggers| {
        triggers.review_send(&agent.id, &checkout.project_id)
    })
    .unwrap_or_default();
    let sent = publish(backend, &item, &reader, &read, &response, send, started).await;
    Ended::Written { response, sent }
}

async fn answer(
    backend: &HttpBackend,
    agent: &ResidentAgent,
    checkout: &Checkout,
    item: &Item,
    read: &Detail,
) -> Result<String, String> {
    let providers =
        dcc_tauri::commands::provider_commands::list_providers_for_state(&backend.sessions)
            .await?
            .catalog
            .providers;
    let picked = pick(agent, &providers).ok_or("no provider can review")?;
    let own_account = (agent.provider_id.as_deref() == Some(picked.provider_id.as_str())
        && providers.iter().any(|provider| {
            provider.id.0 == picked.provider_id && provider.capabilities.supports_accounts
        }))
    .then(|| agent.account_id.clone());
    let root = checkout.root.clone();
    let rules = tokio::task::spawn_blocking(move || dcc_infra::project_rules::load_rules(&root))
        .await
        .map_err(|error| error.to_string())?;
    let rules = dcc_core::domain::pr_review::rules::section(&rules);
    run_pull_request_review_agent_with_state(
        &backend.sessions,
        RunPullRequestReviewAgentInput {
            working_directory: checkout.root.clone(),
            provider_id: picked.provider_id,
            model: picked.model,
            provider_runtime: agent_run_runtime(None, own_account),
            prompt: review_prompt(item, read, "", &rules),
            agent_id: Some(agent.id.clone()),
            effort: picked.effort,
            pull_request: PullRequestToRead::of(item, read, "", &rules),
        },
    )
    .await
    .map(|output| output.response)
}

/// Submits the review where it was granted, unless the person's account
/// reviewed the pull request since `started`; when that cannot be read, it
/// waits for the person.
async fn publish(
    backend: &HttpBackend,
    item: &Item,
    reader: &Item,
    read: &Detail,
    response: &str,
    send: ReviewSend,
    started: chrono::DateTime<Utc>,
) -> Option<Result<SentReview, NotSent>> {
    let login = reader.forge_login.as_deref();
    let review = match prepare(response, reader, read, login, send)? {
        Ok(review) => review,
        Err(why) => return Some(Err(why)),
    };
    if let Some(login) = login {
        match detail(backend, item, false).await {
            Ok(now) if !reviewed_since(&now, login, started) => {}
            Ok(_) => return Some(Err(NotSent::AlreadyReviewed)),
            Err(error) => return Some(Err(NotSent::Refused(error))),
        }
    }
    let input = serde_json::from_value::<PullRequestHubSubmitReviewInput>(json!({
        "repositoryRoot": item.repository_root,
        "number": item.number,
        "body": review.body,
        "event": review.event.key(),
        "comments": review.comments,
        "forgeLogin": item.forge_login,
    }));
    let submitted = match input {
        Ok(input) => {
            forge_commands::pull_request_hub_submit_review_with_state(&backend.workspace, input)
                .await
        }
        Err(error) => Err(error.to_string()),
    };
    let submitted = submitted.and_then(|output| {
        serde_json::to_value(output)
            .and_then(serde_json::from_value)
            .map_err(|error| error.to_string())
    });
    Some(
        submitted
            .map_err(NotSent::Refused)
            .and_then(|result| settled(review.event, result)),
    )
}
