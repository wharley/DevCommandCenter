//! The "Pull Requests" hub in the center (`PullRequestsHub`): the open pull
//! requests across the projects on the left (filters, search, cards), the
//! chosen one on the right — open its task or "Trabalhar nisto", open it on
//! the forge — and its summary (branch, facts, description, checks,
//! activity) with a comment box. Under 780px only one side shows, with
//! "Voltar". A GitHub pull request merges from here, after a confirmation;
//! its code tab reads the patches and sends a review, with the built-in
//! reviewer's help when the person asks for it.

mod code;
mod detail;
mod journey;
mod list;
mod actions;
mod checks;
mod merge;
mod merge_options;
mod origin;
#[cfg(test)]
mod news_tests;
mod request_review;
mod reviewer;
mod sections;
mod summary_guide;
mod summary_review;
#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AppContext, BorrowAppContext, Context, Entity, EventEmitter, Focusable, IntoElement, Render,
    Subscription, Window,
};

use crate::data::desktop_api::{ApiError, DesktopApi};
use crate::data::pr_hub::{Detail, Filter, Item, List, filtered};
use crate::data::pr_news::PrNews;
use crate::i18n::Translate;
use crate::ui::text_input::{TextInput, TextInputEvent};
use crate::ui::{TextArea, TextAreaEvent, Toaster};

/// `staleTime: 20_000` for a pull request's detail.
const DETAIL_FRESH: Duration = Duration::from_secs(20);
/// `dcc-pr-hub`'s container query.
const NARROW: f32 = 780.0;

/// The selected one's detail: its id, when it was read, and what came.
pub(crate) type DetailRead = (String, Instant, Option<Result<Detail, String>>);

pub enum PrHubEvent {
    /// "Abrir tarefa".
    OpenTask(String),
    /// "Trabalhar nisto" made a task: it opens with the composer in focus.
    Created(String),
    /// A step of the task's origin: that agent's conversation.
    OpenAgentRoom { agent_id: String },
    /// "Abrir projeto…" on an issue outside the projects.
    OpenProject,
}

pub struct PrHub {
    pub(crate) api: Option<DesktopApi>,
    /// `None` while the first read runs.
    pub(crate) list: Option<Result<List, String>>,
    pub(crate) fetching: bool,
    /// The forges were read since the hub opened: the list is not only the
    /// one kept from last time (`pr_hub_cache`).
    pub(crate) fresh: bool,
    pub(crate) filter: Filter,
    pub(crate) search: Entity<TextInput>,
    pub(crate) selected: Option<String>,
    /// Narrow: the detail in front of the list.
    pub(crate) detail_open: bool,
    pub(crate) detail: Option<DetailRead>,
    /// Where the picked pull request's task came from (`origin`).
    pub(crate) origin: origin::PrOrigin,
    pub(crate) comment: Entity<TextArea>,
    pub(crate) sending: bool,
    /// "Pedir revisão" open on the summary's review card.
    pub(crate) reviewer_picker: Option<request_review::ReviewerPicker>,
    /// A reviewer is being asked on the forge.
    pub(crate) requesting_review: bool,
    pub(crate) comment_error: Option<String>,
    pub(crate) working_on: Option<String>,
    /// The merge method picked, waiting for its confirmation.
    pub(crate) pending_merge: Option<&'static str>,
    pub(crate) merging: bool,
    /// "Apagar o branch" in the merge dialog.
    pub(crate) merge_delete_branch: bool,
    pub(crate) merge_error: Option<String>,
    /// Update, close, reopen and delete the branch; and the closed ones.
    pub(crate) actions: actions::PrActions,
    /// The checks' logs asked for, and a re-run in flight.
    pub(crate) checks: checks::CheckLogs,
    pub(crate) tab: code::Tab,
    /// The code tab's read, with the patches.
    pub(crate) code_detail: Option<DetailRead>,
    pub(crate) review: code::CodeReview,
    /// The reviewer, the providers and the composer's pick, from the shell.
    pub(crate) sources: reviewer::ReviewerSources,
    /// What the reviewer's panel picked to run reviews on.
    pub(crate) review_pick: crate::data::pr_review_pick::ReviewPick,
    /// The accounts picked for new conversations, read as the panel opens.
    pub(crate) account_picks: crate::data::account_selection::Selection,
    /// A pull request asked to open, waiting for the list.
    pub(crate) requested: Option<String>,
    /// The pull requests with news when the hub opened, by URL: they come
    /// first, and stay where they are once opened (seen) until it opens again.
    news_order: Vec<String>,
    /// The next search sets `news_order` (the hub just opened).
    reorder: bool,
    /// Sections folded by hand.
    pub(crate) toggled_sections: std::collections::HashSet<crate::data::pr_sections::Section>,
    /// The hub's width, measured as it paints.
    pub(crate) width: Rc<Cell<f32>>,
    /// The "Issues" side of the switch, made when first shown.
    pub(crate) issues: Option<(Entity<crate::screens::issue_hub::IssueHub>, Subscription)>,
    pub(crate) showing_issues: bool,
    _inputs: Vec<Subscription>,
}

impl EventEmitter<PrHubEvent> for PrHub {}

fn message(error: ApiError, cx: &gpui::App) -> String {
    error.text(cx)
}

impl PrHub {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = cx.t("pullRequests.search");
        let search = cx.new(|cx| TextInput::new(window, cx).with_placeholder(placeholder));
        let comment_placeholder = cx.t("pullRequests.commentPlaceholder");
        let comment = cx.new(|cx| TextArea::new(window, cx).with_placeholder(comment_placeholder));
        let (review, review_inputs) = code::CodeReview::new(window, cx);
        let mut inputs = vec![
            cx.subscribe(&search, |hub, _, event, cx| {
                if matches!(event, TextInputEvent::Changed) {
                    hub.follow_selection(cx);
                    cx.notify();
                }
            }),
            cx.subscribe(&comment, |_, area, event, cx| match event {
                // A comment runs over lines: Enter is a new one.
                TextAreaEvent::Submitted => area.update(cx, |area, cx| area.insert("\n", cx)),
                TextAreaEvent::Changed => cx.notify(),
                _ => {}
            }),
        ];
        inputs.extend(review_inputs);
        inputs.push(
            cx.observe_global::<crate::data::pr_review_jobs::PrReviewJobs>(|hub, cx| {
                hub.apply_review_job(cx);
                cx.notify();
            }),
        );
        inputs.push(cx.observe_global::<PrNews>(|_, cx| cx.notify()));
        inputs.push(
            cx.observe_global::<crate::markdown::files::FileRequest>(|hub, cx| {
                hub.open_requested_file(cx)
            }),
        );
        let mut hub = Self {
            api: if cfg!(test) { None } else { DesktopApi::load() },
            // The last list at once; the forges are read behind it.
            list: crate::data::pr_hub_cache::load().map(Ok),
            fetching: false,
            fresh: false,
            filter: Filter::default(),
            search,
            selected: None,
            detail_open: false,
            detail: None,
            origin: Default::default(),
            comment,
            sending: false,
            reviewer_picker: None,
            requesting_review: false,
            comment_error: None,
            working_on: None,
            pending_merge: None,
            merging: false,
            merge_delete_branch: false,
            merge_error: None,
            actions: actions::PrActions::new(window, cx),
            checks: checks::CheckLogs::default(),
            tab: code::Tab::Summary,
            code_detail: None,
            review,
            sources: reviewer::ReviewerSources::default(),
            review_pick: crate::data::pr_review_pick::load(),
            account_picks: crate::data::account_selection::load(),
            requested: None,
            news_order: Vec::new(),
            reorder: true,
            toggled_sections: Default::default(),
            width: Rc::new(Cell::new(1200.0)),
            issues: None,
            showing_issues: false,
            _inputs: inputs,
        };
        hub.refresh(cx);
        hub
    }

    pub(crate) fn narrow(&self) -> bool {
        self.width.get() < NARROW
    }

    pub(crate) fn items(&self) -> &[Item] {
        match &self.list {
            Some(Ok(list)) => &list.items,
            _ => &[],
        }
    }

    pub(crate) fn visible(&self, cx: &gpui::App) -> Vec<Item> {
        let items = filtered(
            self.items(),
            self.filter,
            self.search.read(cx).text(),
            |item| crate::data::pr_news::reviewed(item, cx),
        );
        let first = |item: &&Item| self.news_order.contains(&item.url);
        let (mut news, rest): (Vec<&Item>, Vec<&Item>) = items.into_iter().partition(first);
        news.extend(rest);
        // In sections, what needs the person first (`pr_sections`).
        crate::data::pr_sections::grouped(self.filter, &news, |item| self.review_of(item, cx))
            .into_iter()
            .flat_map(|(_, rows)| rows)
            .cloned()
            .collect()
    }

    /// The person's latest review of it, and whether it has news: news seen
    /// since the hub opened keeps it where it was.
    fn review_of(&self, item: &Item, cx: &gpui::App) -> (Option<String>, bool) {
        (
            crate::data::pr_news::my_review(item, cx),
            crate::data::pr_news::is_new(item, cx) || self.news_order.contains(&item.url),
        )
    }

    /// The section a pull request of the list is in.
    pub(crate) fn section_of(
        &self,
        item: &Item,
        cx: &gpui::App,
    ) -> Option<crate::data::pr_sections::Section> {
        let (mine, new) = self.review_of(item, cx);
        crate::data::pr_sections::section_of(self.filter, item, mine.as_deref(), new)
    }

    pub(crate) fn section_folded(&self, section: crate::data::pr_sections::Section) -> bool {
        self.toggled_sections.contains(&section)
    }

    pub(crate) fn toggle_section(
        &mut self,
        section: crate::data::pr_sections::Section,
        cx: &mut Context<Self>,
    ) {
        if !self.toggled_sections.remove(&section) {
            self.toggled_sections.insert(section);
        }
        cx.notify();
    }

    pub(crate) fn selected_item(&self, cx: &gpui::App) -> Option<Item> {
        let id = self.selected.as_deref()?;
        self.visible(cx)
            .into_iter()
            .find(|item| item.id == id)
            // The one just closed is no longer listed, and stays on screen.
            .or_else(|| self.actions.held.clone().filter(|item| item.id == id))
    }

    /// The first visible one when the chosen one is no longer listed.
    fn follow_selection(&mut self, cx: &mut Context<Self>) {
        let visible = self.visible(cx);
        let kept = self
            .selected
            .as_deref()
            .is_some_and(|id| {
                visible.iter().any(|item| item.id == id)
                    || self.actions.held.as_ref().is_some_and(|held| held.id == id)
            });
        if !kept {
            self.selected = visible.first().map(|item| item.id.clone());
        }
        self.ensure_detail(cx);
    }

    /// The hub opened from the sidebar: read again, news first.
    pub fn reopen(&mut self, cx: &mut Context<Self>) {
        self.reorder = true;
        self.refresh(cx);
        if self.showing_issues
            && let Some((issues, _)) = &self.issues
        {
            issues.update(cx, |issues, cx| issues.refresh(cx));
        }
    }

    /// The task's issue chip ("Ver no hub"): the Issues side on it.
    pub fn open_issue(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        self.show_issues(true, window, cx);
        if let Some((issues, _)) = &self.issues {
            issues.update(cx, |issues, cx| issues.request(url, cx));
        }
    }

    /// The switch: the issues (read again each time they are shown) or
    /// the pull requests.
    pub(crate) fn show_issues(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        use crate::screens::issue_hub::{IssueHub, IssueHubEvent};
        self.showing_issues = on;
        if on {
            if self.issues.is_none() {
                let issues = cx.new(|cx| IssueHub::new(window, cx));
                let events = cx.subscribe_in(&issues, window, |hub, _, event, window, cx| {
                    match event {
                        IssueHubEvent::ShowPullRequests => hub.show_issues(false, window, cx),
                        IssueHubEvent::Created(task) => cx.emit(PrHubEvent::Created(task.clone())),
                        IssueHubEvent::OpenTask(task) => {
                            cx.emit(PrHubEvent::OpenTask(task.clone()))
                        }
                        IssueHubEvent::OpenProject => cx.emit(PrHubEvent::OpenProject),
                    }
                });
                self.issues = Some((issues, events));
            }
            if let Some((issues, _)) = &self.issues {
                issues.update(cx, |issues, cx| issues.refresh(cx));
                let focus = issues.focus_handle(cx);
                window.focus(&focus, cx);
            }
        }
        cx.notify();
    }

    /// `listQuery.refetch()`
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.api.clone() else {
            return;
        };
        if self.fetching {
            return;
        }
        self.fetching = true;
        cx.notify();
        self.read_reviewed(api.clone(), cx);
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move {
                    let mut read = api.pr_hub_list();
                    if let Ok(list) = &mut read {
                        crate::data::pr_hub_machines::add(&api, list);
                        crate::data::pr_hub_cache::save(list);
                    }
                    read
                })
                .await;
            let _ = this.update(cx, |hub, cx| {
                hub.fetching = false;
                hub.fresh = true;
                hub.list = Some(read.map_err(|error| message(error, cx)));
                hub.follow_selection(cx);
                hub.follow_request(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.filter = filter;
        self.follow_selection(cx);
        cx.notify();
    }

    pub(crate) fn select(&mut self, id: String, cx: &mut Context<Self>) {
        // Another one picked: the closed one leaves the screen.
        if self.actions.held.as_ref().is_some_and(|held| held.id != id) {
            self.actions.held = None;
        }
        self.selected = Some(id);
        self.detail_open = true;
        self.see_selected(cx);
        self.ensure_detail(cx);
        cx.notify();
    }

    /// The pull request the person opened: what came since the review is
    /// seen. Not the one the hub shows by itself, whose tag must stay.
    fn see_selected(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.selected_item(cx) else {
            return;
        };
        if crate::data::pr_news::is_new(&item, cx) {
            cx.update_global::<PrNews, _>(|news, _| {
                news.mark_seen(&item.url);
            });
        }
    }

    /// The pull requests the person reviewed, read with the list (one search
    /// for every repository): the hub on screen counts its news and
    /// announces none.
    fn read_reviewed(&mut self, api: DesktopApi, cx: &mut Context<Self>) {
        if !cx.has_global::<PrNews>() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { api.pr_hub_reviewed(true) })
                .await;
            if let Ok(list) = read {
                let _ = this.update(cx, |hub, cx| {
                    let order = cx.update_global::<PrNews, _>(|news, _| {
                        news.read(list.items);
                        news.news_urls()
                    });
                    if std::mem::take(&mut hub.reorder) {
                        hub.news_order = order;
                        hub.follow_selection(cx);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// The selected one's detail, read again after 20s.
    pub(crate) fn ensure_detail(&mut self, cx: &mut Context<Self>) {
        self.sync_review(cx);
        self.ensure_code_detail(cx);
        let Some(item) = self.selected_item(cx) else {
            return;
        };
        let fresh = self
            .detail
            .as_ref()
            .is_some_and(|(id, at, _)| *id == item.id && at.elapsed() < DETAIL_FRESH);
        if fresh {
            return;
        }
        let Some(api) = self.api.clone() else {
            return;
        };
        let id = item.id.clone();
        self.detail = Some((id.clone(), Instant::now(), None));
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { api.pr_hub_detail(&item, false) })
                .await;
            let _ = this.update(cx, |hub, cx| {
                if let Some((current, _, result)) = hub.detail.as_mut()
                    && *current == id
                {
                    *result = Some(read.map_err(|error| message(error, cx)));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn send_comment(&mut self, cx: &mut Context<Self>) {
        let body = self.comment.read(cx).text().to_string();
        let (Some(api), Some(item)) = (self.api.clone(), self.selected_item(cx)) else {
            return;
        };
        if body.trim().is_empty() || self.sending {
            return;
        }
        self.sending = true;
        self.comment_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let sent = cx
                .background_executor()
                .spawn(async move { api.pr_hub_comment(&item, &body) })
                .await;
            let _ = this.update(cx, |hub, cx| {
                hub.sending = false;
                match sent {
                    Ok(()) => {
                        hub.comment.update(cx, |area, cx| area.set_text("", cx));
                        hub.detail = None;
                        hub.ensure_detail(cx);
                        hub.refresh(cx);
                    }
                    Err(error) => hub.comment_error = Some(message(error, cx)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `handleWorkOnPullRequest`: a task from the pull request's URL.
    pub(crate) fn work_on(&mut self, cx: &mut Context<Self>) {
        let (Some(api), Some(item)) = (self.api.clone(), self.selected_item(cx)) else {
            return;
        };
        if self.working_on.is_some() {
            return;
        }
        self.working_on = Some(item.id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let created = cx
                .background_executor()
                .spawn(async move {
                    let (api, root) = api.of_item(&item);
                    let created = api.create_from_source_url(
                        &item.project_id,
                        &root,
                        &item.url,
                        None,
                        item.forge_login.as_deref(),
                    );
                    api.read_back();
                    created
                })
                .await;
            let _ = this.update(cx, |hub, cx| {
                hub.working_on = None;
                match created {
                    Ok(task) => {
                        cx.emit(PrHubEvent::Created(task.workspace_id));
                        hub.refresh(cx);
                    }
                    Err(error) => Toaster::error(message(error, cx), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for PrHub {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.showing_issues
            && let Some((issues, _)) = &self.issues
        {
            return issues.clone().into_any_element();
        }
        self.sync_origin(cx);
        self.render_hub(window, cx)
    }
}
