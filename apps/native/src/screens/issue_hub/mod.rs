//! The hub's "Issues" (A2): the open issues of the person's GitHub projects
//! on the left (filters, search, rows), the picked one on the right — its
//! description, labels and last comments — with "Começar tarefa" (⌘↩): a
//! task in the issue's project, in a protected worktree, that opens with the
//! issue in the composer. An issue that already has a task offers "Abrir
//! tarefa". One read when the tab opens; the detail when an issue is picked.

mod detail;
mod list;
#[cfg(test)]
mod tests;

pub(crate) use list::hub_switch;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use dcc_core::domain::issue_task::IssueDetail;
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, Render,
    Subscription, Window,
};

use crate::data::desktop_api::DesktopApi;
use crate::data::issue_hub::{self, Elsewhere, IssueFilter, IssueItem, IssueList};
use crate::i18n::Translate;
use crate::markdown::{Block, parse};
use crate::ui::Toaster;
use crate::ui::text_input::{TextInput, TextInputEvent};

pub(crate) const CONTEXT: &str = "IssueHub";
/// Under this, one side at a time, like the pull requests.
const NARROW: f32 = 780.0;

gpui::actions!(
    issue_hub,
    [
        /// ⌘↩: "Começar tarefa", or "Abrir tarefa" when it has one.
        StartIssueTask,
        /// ↓ in the list: the next issue.
        NextIssue,
        /// ↑ in the list: the one before.
        PreviousIssue,
    ]
);

pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        gpui::KeyBinding::new("cmd-enter", StartIssueTask, Some(CONTEXT)),
        gpui::KeyBinding::new("down", NextIssue, Some(CONTEXT)),
        gpui::KeyBinding::new("up", PreviousIssue, Some(CONTEXT)),
    ]);
}

pub enum IssueHubEvent {
    /// The "Pull requests" side of the switch.
    ShowPullRequests,
    /// "Começar tarefa" made one: it opens with the composer in focus.
    Created(String),
    /// "Abrir tarefa".
    OpenTask(String),
    /// "Abrir projeto…" on an issue outside the projects.
    OpenProject,
}

/// Parsed markdown by id, with the text it was parsed from.
type MarkdownCache = RefCell<HashMap<String, (String, Rc<Vec<Block>>)>>;

/// The picked issue's detail: its URL and what came (`None` while read).
pub(crate) type DetailRead = (String, Option<Result<IssueDetail, String>>);

pub struct IssueHub {
    pub(crate) api: Option<DesktopApi>,
    /// `None` until the first read ends.
    pub(crate) list: Option<Result<IssueList, String>>,
    /// The check-in's last search for issues assigned to the person.
    asked: Vec<crate::data::pr_hub::Asked>,
    /// Assigned to the person in repositories that are not their projects.
    pub(crate) elsewhere: Vec<Elsewhere>,
    pub(crate) fetching: bool,
    /// The last read that failed while an older list stays on screen.
    pub(crate) stale: Option<String>,
    /// When the list on screen was read ("13:40").
    pub(crate) read_at: Option<String>,
    pub(crate) filter: IssueFilter,
    pub(crate) search: Entity<TextInput>,
    /// The picked issue's URL.
    pub(crate) selected: Option<String>,
    /// Narrow: the detail in front of the list.
    pub(crate) detail_open: bool,
    pub(crate) detail: Option<DetailRead>,
    pub(crate) starting: bool,
    /// An issue asked to open (the task's chip), waiting for the list.
    requested: Option<String>,
    markdown: MarkdownCache,
    pub(crate) focus: FocusHandle,
    pub(crate) width: Rc<Cell<f32>>,
    _inputs: Vec<Subscription>,
}

impl EventEmitter<IssueHubEvent> for IssueHub {}

impl Focusable for IssueHub {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl IssueHub {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = cx.t("issues.search");
        let search = cx.new(|cx| TextInput::new(window, cx).with_placeholder(placeholder));
        let inputs = vec![cx.subscribe(&search, |hub, _, event, cx| {
            if matches!(event, TextInputEvent::Changed) {
                hub.follow_selection(cx);
                cx.notify();
            }
        })];
        Self {
            api: if cfg!(test) { None } else { DesktopApi::load() },
            list: None,
            asked: Vec::new(),
            elsewhere: Vec::new(),
            fetching: false,
            stale: None,
            read_at: None,
            filter: IssueFilter::default(),
            search,
            selected: None,
            detail_open: false,
            detail: None,
            starting: false,
            requested: None,
            markdown: RefCell::new(HashMap::new()),
            focus: cx.focus_handle(),
            width: Rc::new(Cell::new(1200.0)),
            _inputs: inputs,
        }
    }

    pub(crate) fn narrow(&self) -> bool {
        self.width.get() < NARROW
    }

    pub(crate) fn items(&self) -> &[IssueItem] {
        match &self.list {
            Some(Ok(list)) => &list.items,
            _ => &[],
        }
    }

    pub(crate) fn visible(&self, cx: &App) -> Vec<IssueItem> {
        issue_hub::filtered(self.items(), self.filter, self.search.read(cx).text())
    }

    /// The assigned issues outside the projects, under "Para mim" only.
    pub(crate) fn visible_elsewhere(&self, cx: &App) -> Vec<Elsewhere> {
        if self.filter != IssueFilter::ForMe {
            return Vec::new();
        }
        let query = self.search.read(cx).text().trim().to_lowercase();
        self.elsewhere
            .iter()
            .filter(|issue| query.is_empty() || issue.title.to_lowercase().contains(&query))
            .cloned()
            .collect()
    }

    pub(crate) fn selected_item(&self, cx: &App) -> Option<IssueItem> {
        let url = self.selected.as_deref()?;
        self.visible(cx).into_iter().find(|item| item.url == url)
    }

    pub(crate) fn selected_elsewhere(&self, cx: &App) -> Option<Elsewhere> {
        let url = self.selected.as_deref()?;
        self.visible_elsewhere(cx)
            .into_iter()
            .find(|issue| issue.url == url)
    }

    /// The tab opened (or "Atualizar"): the projects' issues, read again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.api.clone() else {
            return;
        };
        if self.fetching {
            return;
        }
        self.fetching = true;
        cx.notify();
        // The assigned issues outside the projects come from the check-in's
        // last search, apart: the list never waits for it.
        let reviewed = api.clone();
        cx.spawn(async move |this, cx| {
            let asked = cx
                .background_executor()
                .spawn(async move { reviewed.pr_hub_reviewed(false) })
                .await;
            let _ = this.update(cx, |hub, cx| {
                if let Ok(reviewed) = asked {
                    hub.asked = reviewed.issues;
                    hub.elsewhere = issue_hub::elsewhere(&hub.asked, hub.items());
                    hub.follow_selection(cx);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { api.issue_hub_list() })
                .await;
            let _ = this.update(cx, |hub, cx| {
                hub.fetching = false;
                match read {
                    Ok(list) => {
                        hub.elsewhere = issue_hub::elsewhere(&hub.asked, &list.items);
                        hub.list = Some(Ok(list));
                        hub.stale = None;
                        hub.read_at = Some(chrono::Local::now().format("%H:%M").to_string());
                    }
                    Err(error) => {
                        let text = error.text(cx);
                        if matches!(hub.list, Some(Ok(_))) {
                            hub.stale = Some(text);
                        } else {
                            hub.list = Some(Err(text));
                        }
                    }
                }
                hub.follow_selection(cx);
                // Asked for and not open any more: the list as it is.
                hub.requested = None;
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn set_filter(&mut self, filter: IssueFilter, cx: &mut Context<Self>) {
        self.filter = filter;
        self.follow_selection(cx);
        cx.notify();
    }

    /// The task's chip: that issue, under "Todas", once the list has it.
    pub fn request(&mut self, url: String, cx: &mut Context<Self>) {
        self.filter = IssueFilter::All;
        self.requested = Some(url);
        self.follow_selection(cx);
        cx.notify();
    }

    /// The pick stays when it is still listed; else the first one.
    fn follow_selection(&mut self, cx: &mut Context<Self>) {
        let listed: Vec<String> = self
            .visible(cx)
            .into_iter()
            .map(|item| item.url)
            .chain(
                self.visible_elsewhere(cx)
                    .into_iter()
                    .map(|issue| issue.url),
            )
            .collect();
        if let Some(url) = self.requested.clone()
            && listed.contains(&url)
        {
            self.requested = None;
            self.select(url, cx);
            return;
        }
        let keep = self
            .selected
            .as_ref()
            .is_some_and(|url| listed.contains(url));
        if !keep {
            match listed.first().cloned() {
                Some(url) => self.select(url, cx),
                None => self.selected = None,
            }
        }
    }

    pub(crate) fn select(&mut self, url: String, cx: &mut Context<Self>) {
        self.selected = Some(url);
        self.detail_open = true;
        self.ensure_detail(cx);
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let listed: Vec<String> = self
            .visible(cx)
            .into_iter()
            .map(|item| item.url)
            .chain(
                self.visible_elsewhere(cx)
                    .into_iter()
                    .map(|issue| issue.url),
            )
            .collect();
        if listed.is_empty() {
            return;
        }
        let at = self
            .selected
            .as_ref()
            .and_then(|url| listed.iter().position(|other| other == url));
        let next = match at {
            Some(at) => (at as isize + by).clamp(0, listed.len() as isize - 1) as usize,
            None => 0,
        };
        self.select(listed[next].clone(), cx);
    }

    /// The picked issue's detail, read once per pick.
    pub(crate) fn ensure_detail(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.selected_item(cx) else {
            return;
        };
        if self
            .detail
            .as_ref()
            .is_some_and(|(url, read)| *url == item.url && !matches!(read, Some(Err(_))))
        {
            return;
        }
        let Some(api) = self.api.clone() else {
            return;
        };
        let url = item.url.clone();
        self.detail = Some((url.clone(), None));
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { api.issue_hub_detail(&item) })
                .await;
            let _ = this.update(cx, |hub, cx| {
                if hub.detail.as_ref().is_some_and(|(at, _)| *at == url) {
                    hub.detail = Some((url, Some(read.map_err(|error| error.text(cx)))));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn retry_detail(&mut self, cx: &mut Context<Self>) {
        self.detail = None;
        self.ensure_detail(cx);
        cx.notify();
    }

    /// The picked issue's detail when it has come.
    pub(crate) fn ready_detail(&self, url: &str) -> Option<&IssueDetail> {
        match &self.detail {
            Some((at, Some(Ok(detail)))) if at == url => Some(detail),
            _ => None,
        }
    }

    /// ⌘↩ and the button: its task, else a new one.
    pub(crate) fn start_or_open(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.selected_item(cx) else {
            return;
        };
        match item.task_workspace_id.clone() {
            Some(task) => cx.emit(IssueHubEvent::OpenTask(task)),
            None => self.start(cx),
        }
    }

    /// "Começar tarefa" (also "Começar outra"): waits for the detail, which
    /// is what the agent reads with the first message.
    pub(crate) fn start(&mut self, cx: &mut Context<Self>) {
        let (Some(api), Some(item)) = (self.api.clone(), self.selected_item(cx)) else {
            return;
        };
        let Some(detail) = self.ready_detail(&item.url).cloned() else {
            return;
        };
        if self.starting {
            return;
        }
        self.starting = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let created = cx
                .background_executor()
                .spawn(async move { api.start_issue_task(&item, &detail) })
                .await;
            let _ = this.update(cx, |hub, cx| {
                hub.starting = false;
                match created {
                    Ok(task) => {
                        cx.emit(IssueHubEvent::Created(task.workspace_id));
                        hub.refresh(cx);
                    }
                    Err(error) => Toaster::error(error.text(cx), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A description's or comment's parsed markdown, parsed again only when
    /// it changed.
    pub(crate) fn markdown(&self, id: &str, text: &str) -> Rc<Vec<Block>> {
        let mut cache = self.markdown.borrow_mut();
        if let Some((known, blocks)) = cache.get(id)
            && known == text
        {
            return blocks.clone();
        }
        let blocks = Rc::new(parse(text));
        cache.insert(id.to_string(), (text.to_string(), blocks.clone()));
        blocks
    }

    fn on_start(&mut self, _: &StartIssueTask, _: &mut Window, cx: &mut Context<Self>) {
        self.start_or_open(cx);
    }

    fn on_next(&mut self, _: &NextIssue, _: &mut Window, cx: &mut Context<Self>) {
        self.step(1, cx);
    }

    fn on_previous(&mut self, _: &PreviousIssue, _: &mut Window, cx: &mut Context<Self>) {
        self.step(-1, cx);
    }
}

impl Render for IssueHub {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_hub(window, cx)
    }
}
