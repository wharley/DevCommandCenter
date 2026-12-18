//! "Histórico", the code column's third tab: the task's commits with their
//! lanes, a page at a time; the uncommitted changes on top; a search by
//! message, author or hash; one file's history. Read straight from git in
//! the background, like the column's status; a commit picked here opens on
//! the stage.

mod lanes;
mod refs;
mod view;

#[cfg(test)]
mod tests;

pub(crate) use lanes::lane_color;
pub(super) use view::history;

use std::collections::HashMap;
use std::time::Duration;

use dcc_core::domain::git_history::{LogCommit, LogPage, LogQuery, LogScope};

use crate::data::task_git;
use gpui::{Context, Entity, ListAlignment, ListState, Subscription, Task, px};

use super::{CodeColumn, CodeColumnEvent, CodeColumnTab, Loaded};
use crate::data::git_graph::{GraphBuilder, GraphRow, flat_row};
use crate::ui::text_input::TextInput;

/// A search waits this long for the typing to stop.
const SETTLE: Duration = Duration::from_millis(250);

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HistoryRow {
    /// None: "Mudanças não commitadas".
    pub commit: Option<LogCommit>,
    pub graph: GraphRow,
}

pub(crate) struct History {
    pub scope: LogScope,
    /// One file's history (`git log --follow`).
    pub file: Option<String>,
    /// The search the list shows.
    pub search: String,
    pub input: Option<Entity<TextInput>>,
    pub state: Loaded<()>,
    pub commits: Vec<LogCommit>,
    pub rows: Vec<HistoryRow>,
    builder: GraphBuilder,
    /// The widest the lanes got, so every row lines up.
    pub lanes: usize,
    pub has_more: bool,
    pub loading_more: bool,
    pub head: Option<String>,
    pub base: Option<String>,
    /// Commits on the task's line past its base.
    pub ahead: Option<usize>,
    /// The uncommitted row is in `rows`.
    pub wip: bool,
    /// The row the arrow keys are on, by its commit (None: the uncommitted
    /// row); kept across a reload.
    pub selected: Option<Option<String>>,
    pub list: ListState,
    /// Branch → the worktree that has it out.
    pub worktrees: HashMap<String, String>,
    /// Branch → the other task that has it out.
    pub siblings: HashMap<String, refs::SiblingTask>,
    pub focus: Option<gpui::FocusHandle>,
    /// What the shown list was read for; an older read is dropped.
    generation: u64,
    _load: Option<Task<()>>,
    _more: Option<Task<()>>,
    _head: Option<Task<()>>,
    _settle: Option<Task<()>>,
    pub(super) _input: Option<Subscription>,
}

impl History {
    pub fn new() -> Self {
        Self {
            scope: LogScope::Task,
            file: None,
            search: String::new(),
            input: None,
            state: Loaded::Pending,
            commits: Vec::new(),
            rows: Vec::new(),
            builder: GraphBuilder::default(),
            lanes: 1,
            has_more: false,
            loading_more: false,
            head: None,
            base: None,
            ahead: None,
            wip: false,
            selected: None,
            list: ListState::new(0, ListAlignment::Top, px(400.0)),
            worktrees: HashMap::new(),
            siblings: HashMap::new(),
            focus: None,
            generation: 0,
            _load: None,
            _more: None,
            _head: None,
            _settle: None,
            _input: None,
        }
    }

    /// Lanes only for the whole line: a search or a file is a flat list.
    pub fn graph(&self) -> bool {
        self.search.is_empty() && self.file.is_none()
    }

    /// The rows again from the commits read, with or without the
    /// uncommitted row on top.
    fn rebuild(&mut self, wip: bool) {
        let graph = self.graph();
        self.wip = wip && graph;
        self.builder = GraphBuilder::new(self.head.clone(), self.base.clone());
        self.rows.clear();
        if self.wip
            && let Some(row) = self.builder.uncommitted()
        {
            self.rows.push(HistoryRow {
                commit: None,
                graph: row,
            });
        }
        let commits = std::mem::take(&mut self.commits);
        self.push_rows(&commits);
        self.commits = commits;
        self.list.reset(self.item_count());
    }

    fn push_rows(&mut self, commits: &[LogCommit]) {
        let graph = self.graph();
        for commit in commits {
            let row = if graph {
                self.builder.push(commit)
            } else {
                flat_row()
            };
            self.lanes = self.lanes.max(row.width);
            self.rows.push(HistoryRow {
                commit: Some(commit.clone()),
                graph: row,
            });
        }
    }

    /// The rows, and "Carregando mais commits…" while more can come.
    pub fn item_count(&self) -> usize {
        self.rows.len() + usize::from(self.has_more)
    }

    pub fn selected_index(&self) -> Option<usize> {
        let wanted = self.selected.as_ref()?;
        self.rows
            .iter()
            .position(|row| row.commit.as_ref().map(|c| &c.sha) == wanted.as_ref())
    }
}

impl CodeColumn {
    fn history_query(&self, skip: usize) -> LogQuery {
        LogQuery {
            scope: self.history.scope,
            base: self.history_base(),
            path: self.history.file.clone(),
            search: Some(self.history.search.clone()).filter(|search| !search.is_empty()),
            skip,
            limit: dcc_infra::git_history::LOG_PAGE,
        }
    }

    /// The task's base branch, once the task is read (on a machine, once
    /// its changes are).
    pub(super) fn history_base(&self) -> Option<String> {
        let machine = || match &self.remote.changes {
            Some(Ok(changes)) => Some(changes.base_branch.clone()),
            _ => None,
        };
        self.delivery
            .task
            .as_ref()
            .map(|task| task.base_branch.clone())
            .or_else(machine)
            .map(|base| base.trim().to_string())
            .filter(|base| !base.is_empty())
    }

    /// The first page again: on opening the tab, another scope, search or
    /// file, a new HEAD, "Atualizar".
    pub(crate) fn load_history(&mut self, cx: &mut Context<Self>) {
        let Some(place) = self.place() else {
            return;
        };
        self.history.generation += 1;
        let generation = self.history.generation;
        let query = self.history_query(0);
        let base = query.base.clone();
        // A reload keeps the rows on screen until the new ones come.
        if !matches!(self.history.state, Loaded::Ready(())) {
            self.history.state = Loaded::Pending;
        }
        self.history._more = None;
        self.history.loading_more = false;
        self.history._load = Some(cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move {
                    let page = task_git::log(&place, &query)?;
                    let around = task_git::history_place(&place, base.as_deref());
                    Ok::<_, String>((page, around.worktrees, around.ahead))
                })
                .await;
            let _ = this.update(cx, |column, cx| {
                if column.history.generation != generation {
                    return;
                }
                match read {
                    Ok((page, worktrees, ahead)) => {
                        column.history.worktrees = worktrees.into_iter().collect();
                        column.history.ahead = ahead;
                        column.show_history_page(page, cx);
                    }
                    Err(error) => column.history.state = Loaded::Failed(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn show_history_page(&mut self, page: LogPage, cx: &mut Context<Self>) {
        let base = self.history_base();
        let wip = self.change_count() > 0;
        let history = &mut self.history;
        history.head = page.head;
        history.base = base;
        history.commits = page.commits;
        history.has_more = page.has_more;
        history.lanes = 1;
        history.state = Loaded::Ready(());
        history.rebuild(wip);
        self.refresh_siblings(cx);
        let history = &mut self.history;
        // The selection stays on its commit; one that left the list goes.
        if history.selected_index().is_none() {
            history.selected = None;
        }
        cx.notify();
    }

    /// The next page, as the list reaches its end.
    pub(crate) fn load_more_history(&mut self, cx: &mut Context<Self>) {
        let history = &self.history;
        if !history.has_more || history.loading_more || history.state != Loaded::Ready(()) {
            return;
        }
        let Some(place) = self.place() else {
            return;
        };
        let generation = history.generation;
        let query = self.history_query(history.commits.len());
        self.history.loading_more = true;
        self.history._more = Some(cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { task_git::log(&place, &query) })
                .await;
            let _ = this.update(cx, |column, cx| {
                let history = &mut column.history;
                if history.generation != generation {
                    return;
                }
                history.loading_more = false;
                match read {
                    Ok(page) => {
                        let start = history.item_count();
                        history.has_more = page.has_more;
                        history.push_rows(&page.commits);
                        history.commits.extend(page.commits);
                        // The loading row becomes the new rows.
                        let removed = start.saturating_sub(1)..start;
                        let inserted = history.item_count() - removed.start;
                        history.list.splice(removed, inserted);
                    }
                    // Paging stops; "Atualizar" reads again.
                    Err(_) => {
                        let start = history.item_count();
                        history.has_more = false;
                        history.list.splice(start.saturating_sub(1)..start, 0);
                    }
                }
                cx.notify();
            });
        }));
    }

    /// After each status: a commit, a checkout or a reset moved HEAD, and
    /// the list reads again; the uncommitted row follows the changes.
    pub(crate) fn follow_history(&mut self, cx: &mut Context<Self>) {
        if self.tab != CodeColumnTab::History || self.history.state != Loaded::Ready(()) {
            return;
        }
        let wip = self.change_count() > 0 && self.history.graph();
        if wip != self.history.wip {
            self.history.rebuild(wip);
            cx.notify();
        }
        // The other tasks' agents start and stop.
        self.refresh_siblings(cx);
        let Some(place) = self.place() else {
            return;
        };
        let shown = self.history.head.clone();
        self.history._head = Some(cx.spawn(async move |this, cx| {
            let head = cx
                .background_executor()
                .spawn(async move { task_git::head(&place) })
                .await;
            if head != shown {
                let _ = this.update(cx, |column, cx| column.load_history(cx));
            }
        }));
    }

    fn refresh_siblings(&mut self, cx: &mut Context<Self>) {
        let Some(sidebar) = self.sidebar.as_ref().and_then(|s| s.upgrade()) else {
            return;
        };
        self.history.siblings = refs::siblings(
            &self.history.worktrees,
            self.place().as_ref(),
            sidebar.read(cx),
        );
    }

    /// The task came (or changed): its base decides the line and colors.
    pub(crate) fn history_task_read(&mut self, cx: &mut Context<Self>) {
        if self.tab == CodeColumnTab::History
            && self.history.state != Loaded::Pending
            && self.history.base != self.history_base()
        {
            self.load_history(cx);
        }
    }

    pub(crate) fn set_history_scope(&mut self, scope: LogScope, cx: &mut Context<Self>) {
        if self.history.scope != scope {
            self.history.scope = scope;
            self.load_history(cx);
        }
    }

    /// The search field changed: read once the typing settles.
    pub(crate) fn history_search_changed(&mut self, cx: &mut Context<Self>) {
        let Some(input) = &self.history.input else {
            return;
        };
        let search = input.read(cx).text().trim().to_string();
        self.history._settle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            let _ = this.update(cx, |column, cx| {
                if column.history.search != search {
                    column.history.search = search;
                    column.load_history(cx);
                }
            });
        }));
    }

    pub(crate) fn clear_history_search(&mut self, cx: &mut Context<Self>) {
        if let Some(input) = self.history.input.clone() {
            input.update(cx, |input, cx| input.set_text("", cx));
        }
        self.history._settle = None;
        if !self.history.search.is_empty() {
            self.history.search.clear();
            self.load_history(cx);
        }
    }

    /// "Histórico deste arquivo" (the tree, the editor's ⌘⌥H).
    pub fn show_file_history(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        self.history.file = path;
        self.history.selected = None;
        if self.tab != CodeColumnTab::History {
            self.set_tab(CodeColumnTab::History, cx);
        } else {
            self.load_history(cx);
        }
    }

    /// A row picked: its commit on the stage.
    pub(crate) fn open_history_row(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.history.rows.get(index) else {
            return;
        };
        self.history.selected = Some(row.commit.as_ref().map(|c| c.sha.clone()));
        // The task's folder where it lives: the stage reads the commit there.
        match (&row.commit, self.tree_root()) {
            (Some(commit), Some(root)) => cx.emit(CodeColumnEvent::OpenCommit {
                root,
                sha: commit.sha.clone(),
            }),
            // The uncommitted row is what "Mudanças" shows.
            (None, _) => self.set_tab(CodeColumnTab::Changes, cx),
            _ => {}
        }
        cx.notify();
    }

    /// ↑/↓ over the rows.
    pub(crate) fn move_history_selection(&mut self, by: isize, cx: &mut Context<Self>) {
        let rows = &self.history.rows;
        if rows.is_empty() {
            return;
        }
        let next = match self.history.selected_index() {
            Some(index) => (index as isize + by).clamp(0, rows.len() as isize - 1) as usize,
            None => 0,
        };
        self.history.selected = Some(rows[next].commit.as_ref().map(|c| c.sha.clone()));
        self.history.list.scroll_to_reveal_item(next);
        cx.notify();
    }
}
