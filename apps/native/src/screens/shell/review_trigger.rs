//! The Reviewer's first trigger: a pull request the person reviewed got
//! commits or replies (`PrWatch` announces it), so the Reviewer reviews it
//! again by itself — when the person turned that on for it and its ceilings
//! allow (`AgentTriggers`). The review is the hub's own ("Gerar revisão"):
//! its job shows "resultado pronto" and its drafts wait in the hub when the
//! person opens the pull request. Nothing is published, unless the person
//! granted sending for that project (`review_auto_send`).
//!
//! No `gh` is added to find out what changed: the news comes from the one
//! search `PrWatch` already makes. The run reads that pull request (its
//! patches) and runs the review, like the button does.

use std::path::Path;
use std::sync::Arc;

use chrono::Utc;
use dcc_core::domain::pr_review::run::{self, Checkout, pick_repository};
use dcc_core::domain::provider::ProviderDescriptor;
use dcc_core::ports::RepositoryRepo;
use dcc_infra::db::SqliteWorkspaceRepo;
use gpui::{App, BorrowAppContext, Context};

use super::Shell;
use super::review_auto_send::{ReviewOutcome, landed, send_review};
use crate::data::agent_auto_send::ReviewSend;
use crate::data::agent_triggers::{AgentTriggers, Trigger};
use crate::data::agents::AgentRecord;
use crate::data::desktop_api::DesktopApi;
use crate::data::pr_hub::{Item, Reviewed};
use crate::data::pr_review::{AgentRun, PullRequestToRead};
use crate::data::pr_review_agent::review_prompt;
use crate::data::pr_review_jobs::PrReviewJobs;
use crate::data::project_rules::review_section;
use crate::i18n::{Args, Translate};

/// `pick_repository` over DCC's database.
pub(super) fn local_repository(db: &Path, repository: &str) -> Option<Checkout> {
    let repo = SqliteWorkspaceRepo::open(db).ok()?;
    let repositories = futures::executor::block_on(repo.list_repositories()).ok()?;
    pick_repository(&repositories, repository)
}

/// The hub's item for a pull request of the search.
pub(super) fn hub_item(pr: &Reviewed, root: &str, login: Option<String>) -> Option<Item> {
    let found = run::Found {
        url: &pr.url,
        number: pr.number,
        repository: &pr.repository,
        title: &pr.title,
        author: pr.author.as_deref(),
    };
    run::hub_item(found, root, login)
}

/// What the review runs on, as the hub picks it without its panel: the
/// Reviewer's own provider, model and effort, else the composer's.
pub(super) fn review_run(
    reviewer: &AgentRecord,
    providers: &[ProviderDescriptor],
    pick: &(Option<String>, Option<String>),
    root: &str,
    prompt: String,
) -> Option<AgentRun> {
    let own = (
        reviewer.provider_id.as_deref(),
        reviewer.model.as_deref(),
        reviewer.effort.as_deref(),
    );
    let picked = run::review_pick(own, providers, (pick.0.as_deref(), pick.1.as_deref()))?;
    // Its own account on its own provider.
    let provider_runtime = (!cfg!(test))
        .then(|| crate::data::provider_runtime::for_agent(reviewer, &picked.provider_id))
        .flatten();
    Some(AgentRun {
        working_directory: root.to_string(),
        provider_id: picked.provider_id,
        model: picked.model,
        provider_runtime,
        prompt,
        agent_id: Some(reviewer.id.clone()),
        effort: picked.effort,
        pull_request: None,
    })
}

/// Reads the pull request and runs the agent's review of it, off the UI
/// thread. `None` when it is already merged or closed: read here, at the
/// moment of reviewing, because the request may be older than the merge.
pub(super) fn read_and_review(
    agent: &AgentRecord,
    providers: &[ProviderDescriptor],
    pick: &(Option<String>, Option<String>),
    item: &Item,
    send: ReviewSend,
    viewer: Option<String>,
) -> Option<ReviewOutcome> {
    let started = Utc::now();
    // Whose reviews are the person's own: the project's account, else the
    // one the search is made with.
    let reader = Item {
        forge_login: item.forge_login.clone().or(viewer),
        ..item.clone()
    };
    let read = || {
        let api = DesktopApi::load().ok_or_else(|| "DCC is not running".to_string())?;
        let detail = api
            .pr_hub_detail(item, true)
            .map_err(|error| error.to_string())?;
        Ok::<_, String>((api, detail))
    };
    let (api, detail) = match read() {
        Ok(read) => read,
        Err(error) => {
            return Some(ReviewOutcome {
                title: item.title.clone(),
                answer: Err(error),
                sent: None,
            });
        }
    };
    if detail.settled() {
        return None;
    }
    let reader = detail.named(reader);
    let rules = review_section(&item.repository_root);
    let prompt = review_prompt(&reader, &detail, "", &rules);
    let answer = review_run(agent, providers, pick, &item.repository_root, prompt)
        .ok_or_else(|| "no provider can review".to_string())
        .and_then(|mut run| {
            run.pull_request = PullRequestToRead::of(&reader, &detail, "", &rules);
            api.pr_review_agent(&run).map_err(|error| error.to_string())
        });
    let sent = answer
        .as_ref()
        .ok()
        .and_then(|response| send_review(&api, item, &reader, &detail, response, send, started));
    Some(ReviewOutcome {
        title: reader.title,
        answer,
        sent,
    })
}

/// "Revisor revisou de novo" — "acme/app #1014 · 3 comentários para revisar".
fn announce(
    trigger: Trigger,
    reviewer: &str,
    pr: &Reviewed,
    answer: &Result<String, String>,
    cx: &App,
) {
    let key = |what: &str| format!("agents.triggers.{}.{what}", trigger.id());
    let title = cx.t_with(
        &key("done"),
        &Args::default().with("agent", reviewer.to_string()),
    );
    let what = match answer {
        Ok(_) => cx.t(&key("ready")).to_string(),
        Err(_) => cx.t(&key("failed")).to_string(),
    };
    let body = format!("{} #{} · {what}", pr.repository, pr.number);
    crate::ui::attention::notify_away(&title, &body);
}

impl Shell {
    /// News from `PrWatch`: the Reviewer reviews again what its trigger,
    /// its ceilings and the person's checkouts allow.
    pub(super) fn pr_news_arrived(&mut self, news: &[Reviewed], cx: &mut Context<Self>) {
        self.review_pull_requests(Trigger::PrUpdated, news, cx);
    }

    /// The hub's review of each pull request, started by `trigger` for the
    /// Reviewer when it watches for it.
    pub(super) fn review_pull_requests(
        &mut self,
        trigger: Trigger,
        news: &[Reviewed],
        cx: &mut Context<Self>,
    ) {
        let Some(reviewer) = self.watching(trigger, cx).into_iter().next() else {
            return;
        };
        let composer = self.conversation.read(cx).composer.read(cx);
        let providers: Arc<Vec<ProviderDescriptor>> = composer.catalog.clone().unwrap_or_default();
        let pick = (
            composer.session.provider_id.clone(),
            composer.session.model.clone(),
        );
        let db = crate::data::loader::database_path();
        for pr in news {
            let now = Utc::now();
            // One cut short by a quit was allowed and counted when it
            // first started.
            let resumed = self.resuming_review;
            let allowed = cx
                .global::<AgentTriggers>()
                .check(&reviewer.id, trigger, &pr.url, now);
            if allowed.is_err() && !resumed {
                continue;
            }
            // One pull request, one Reviewer: a machine's has it.
            if self
                .sidebar
                .read(cx)
                .answered_on_a_machine(trigger, &pr.repository, cx)
                .is_some()
            {
                continue;
            }
            // Only the pull requests of the agent's projects.
            let Some(Checkout {
                root,
                login,
                project_id,
            }) = local_repository(&db, &pr.repository)
                .filter(|checkout| reviewer.works_in(&checkout.project_id))
            else {
                continue;
            };
            let send = cx
                .global::<AgentTriggers>()
                .review_send(&reviewer.id, &project_id);
            let Some(item) = hub_item(pr, &root, login) else {
                continue;
            };
            // The prompt needs the patches, read in the background below.
            if review_run(&reviewer, &providers, &pick, &root, String::new()).is_none() {
                continue;
            }
            let label = format!("{}#{}", item.repository_name, item.number);
            if !PrReviewJobs::start(cx, &item.id, label.clone(), item.title.clone()) {
                continue;
            }
            PrReviewJobs::started_by_trigger(cx, &item.id, trigger);
            // Written down until it ends, to be started again if the app
            // quits meanwhile.
            crate::data::pr_reviews_running::add(crate::data::pr_reviews_running::RunningReview {
                pr_id: item.id.clone(),
                started_at: now.to_rfc3339(),
                resumed,
                started: crate::data::pr_reviews_running::Started::Trigger {
                    trigger,
                    url: pr.url.clone(),
                    number: pr.number,
                    repository: pr.repository.clone(),
                    title: pr.title.clone(),
                    author: pr.author.clone(),
                },
            });
            if !resumed {
                cx.update_global::<AgentTriggers, _>(|triggers, _| {
                    triggers.record(&reviewer.id, trigger, &pr.url, now)
                });
            }
            let (reviewer, providers, pick, pr) = (
                reviewer.clone(),
                providers.clone(),
                pick.clone(),
                pr.clone(),
            );
            let viewer = self.pr_viewer.clone();
            cx.spawn(async move |_, cx| {
                let id = item.id.clone();
                let name = reviewer.name.clone();
                let answer = cx
                    .background_executor()
                    .spawn(async move {
                        read_and_review(&reviewer, &providers, &pick, &item, send, viewer)
                    })
                    .await;
                let _ = cx.update(|cx| match answer {
                    Some(ReviewOutcome { answer, sent, .. }) => {
                        let told = answer.clone();
                        PrReviewJobs::finish(cx, &id, answer);
                        // Sent: that is the news, not drafts to look at.
                        if !landed(cx, &id, &name, &label, sent) {
                            announce(trigger, &name, &pr, &told, cx);
                        }
                    }
                    // Merged or closed meanwhile: no review, no card.
                    None => PrReviewJobs::dismiss(cx, &id),
                });
            })
            .detach();
        }
    }
}
