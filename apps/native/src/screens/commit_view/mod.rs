//! A commit on the stage, opened from "Histórico": its header (subject,
//! body, author, date, hash, parents, refs, size), what can be done with it
//! in this task (a new task from it, cherry-pick, revert, ask the agent),
//! and its files with the diff of the one picked. Cherry-pick and revert
//! ask first in a strip under the header, and what happened is said in
//! the same strip. Nothing here checks a commit out or sends anything.

mod actions;
mod files;
mod header;
mod strip;

#[cfg(test)]
mod tests;

use dcc_core::domain::git_history::{CommitAction, CommitActionOutcome, CommitDetail};

use crate::data::task_git;
use crate::data::task_place::TaskPlace;
use gpui::{
    AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, KeyBinding, Render,
    Subscription, Task, Window, actions, div, prelude::*,
};

use crate::data::desktop_api::DesktopApi;
use crate::screens::diff_view::DiffView;
use crate::theme::ActiveTheme;
use crate::ui::text_input::TextInput;

actions!(commit_view, [Confirm, Back, OpenParent]);

const CONTEXT: &str = "CommitView";

pub fn bind_keys(cx: &mut gpui::App) {
    cx.bind_keys([
        KeyBinding::new("cmd-enter", Confirm, Some(CONTEXT)),
        KeyBinding::new("escape", Back, Some(CONTEXT)),
        KeyBinding::new("cmd-[", OpenParent, Some(CONTEXT)),
    ]);
}

#[derive(Clone, Debug, PartialEq)]
pub enum CommitViewEvent {
    /// A request for the agent, into the composer.
    AskAgent(String),
    /// "＋ Nova tarefa daqui".
    NewTaskFrom { root: String, sha: String },
    /// A conflicted file, in the editor.
    OpenFile { root: String, path: String },
    /// "Mudanças", where the uncommitted work is.
    ShowChanges,
    /// Esc with nothing to cancel: back to the Chat.
    Back,
    /// The task's commits moved (a new commit, an abort): "Histórico" reads again.
    HistoryChanged,
}

pub(crate) enum Load<T> {
    Loading,
    Ready(T),
    Failed(String),
}

pub(crate) enum FileDiff {
    Loading,
    Ready(Entity<DiffView>),
    Binary,
    Failed(String),
}

/// The strip under the header.
pub(crate) enum Strip {
    /// "Reverter <sha> nesta tarefa?"
    Confirm(CommitAction),
    Running(CommitAction),
    Outcome(CommitAction, CommitActionOutcome),
    Failed(String),
    /// "Criar branch aqui": its name.
    Branch(Entity<TextInput>),
}

pub struct CommitView {
    /// The task's folder as the app names it (its tabs open by it).
    pub(crate) root: String,
    /// Where the task lives: its git reads go there.
    pub(crate) place: TaskPlace,
    pub(crate) sha: String,
    pub(crate) detail: Load<CommitDetail>,
    /// The file whose diff shows.
    pub(crate) file: usize,
    pub(crate) diff: Option<FileDiff>,
    pub(crate) strip: Option<Strip>,
    /// The commit's page on GitHub/GitLab, once read.
    pub(crate) web_url: Option<String>,
    /// The checkout's uncommitted files, for "há N mudanças…".
    pub(crate) dirty: usize,
    pub(crate) focus: FocusHandle,
    /// The message's own scroll, back to the top for each commit.
    pub(crate) body_scroll: gpui::ScrollHandle,
    /// The desktop the actions run through (tests point it elsewhere).
    pub(crate) endpoint: Option<DesktopApi>,
    dark: bool,
    _load: Option<Task<()>>,
    _file: Option<Task<()>>,
    pub(crate) _action: Option<Task<()>>,
    pub(crate) _branch: Option<Subscription>,
}

impl EventEmitter<CommitViewEvent> for CommitView {}

impl Focusable for CommitView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CommitView {
    pub fn new(root: String, sha: String, cx: &mut Context<Self>) -> Self {
        let place = TaskPlace::of(&root, None).unwrap_or(TaskPlace {
            machine: None,
            root: root.clone(),
            task: None,
        });
        let mut view = Self {
            root,
            place,
            sha,
            detail: Load::Loading,
            file: 0,
            diff: None,
            strip: None,
            web_url: None,
            dirty: 0,
            focus: cx.focus_handle(),
            body_scroll: gpui::ScrollHandle::new(),
            endpoint: None,
            dark: cx.theme().appearance == crate::theme::Appearance::Dark,
            _load: None,
            _file: None,
            _action: None,
            _branch: None,
        };
        view.load(cx);
        view
    }

    pub fn sha(&self) -> &str {
        &self.sha
    }

    /// The server that runs the actions: the task's machine, or this Mac.
    pub(crate) fn api(&self) -> Option<DesktopApi> {
        if self.place.is_local() {
            self.endpoint.clone().or_else(DesktopApi::load)
        } else {
            self.place.machine_api()
        }
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let (place, sha) = (self.place.clone(), self.sha.clone());
        self._load = Some(cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { task_git::commit(&place, &sha) })
                .await;
            let _ = this.update(cx, |view, cx| {
                match read {
                    Ok((detail, url)) => {
                        view.web_url = url;
                        // The full name from now on (it may have come short).
                        view.sha = detail.commit.sha.clone();
                        view.detail = Load::Ready(detail);
                        view.pick_file(0, cx);
                    }
                    Err(error) => view.detail = Load::Failed(error),
                }
                cx.notify();
            });
        }));
    }

    /// Another commit in the same view (a parent, the one just created).
    pub fn show(&mut self, sha: String, cx: &mut Context<Self>) {
        self.sha = sha;
        self.detail = Load::Loading;
        self.diff = None;
        self.file = 0;
        self.strip = None;
        self.body_scroll = gpui::ScrollHandle::new();
        self.load(cx);
        cx.notify();
    }

    pub(crate) fn detail(&self) -> Option<&CommitDetail> {
        match &self.detail {
            Load::Ready(detail) => Some(detail),
            _ => None,
        }
    }

    /// The file at `index`, its diff read.
    pub(crate) fn pick_file(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(file) = self.detail().and_then(|d| d.files.get(index)).cloned() else {
            self.diff = None;
            return;
        };
        self.file = index;
        self.diff = Some(FileDiff::Loading);
        let (place, sha, dark) = (self.place.clone(), self.sha.clone(), self.dark);
        self._file = Some(cx.spawn(async move |this, cx| {
            let path = file.path.clone();
            let texts = cx
                .background_executor()
                .spawn(async move {
                    task_git::commit_file(&place, &sha, &file.path, file.old_path.as_deref())
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view
                    .detail()
                    .and_then(|d| d.files.get(view.file))
                    .map(|f| &f.path)
                    != Some(&path)
                {
                    return;
                }
                view.diff = Some(match texts {
                    Ok(texts) if texts.binary => FileDiff::Binary,
                    Ok(texts) => {
                        // A file added or removed reads as one column.
                        let one_side = texts.original.is_empty() || texts.modified.is_empty();
                        FileDiff::Ready(cx.new(|cx| {
                            if one_side {
                                DiffView::new(path, texts.original, texts.modified, dark, cx)
                            } else {
                                DiffView::side_by_side(
                                    path,
                                    texts.original,
                                    texts.modified,
                                    dark,
                                    cx,
                                )
                            }
                        }))
                    }
                    Err(error) => FileDiff::Failed(error),
                });
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// J/K: the next or previous file.
    pub(crate) fn step_file(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.detail().map_or(0, |d| d.files.len());
        if count == 0 {
            return;
        }
        let next = (self.file as isize + by).clamp(0, count as isize - 1) as usize;
        if next != self.file {
            self.pick_file(next, cx);
        }
    }

    /// The theme changed: the diff is colored again.
    fn follow_theme(&mut self, cx: &mut Context<Self>) {
        let dark = cx.theme().appearance == crate::theme::Appearance::Dark;
        if dark != self.dark {
            self.dark = dark;
            if self.diff.is_some() {
                self.pick_file(self.file, cx);
            }
        }
    }

    fn branch_input_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        matches!(&self.strip, Some(Strip::Branch(input))
            if input.read(cx).focus_handle(cx).is_focused(window))
    }
}

impl Render for CommitView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_theme(cx);
        let colors = cx.theme().colors.clone();
        div()
            .id("commit-view")
            .debug_selector(|| "commit-view".into())
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|view, _: &Confirm, _, cx| view.confirm(cx)))
            .on_action(cx.listener(|view, _: &Back, window, cx| view.back(window, cx)))
            .on_action(cx.listener(|view, _: &OpenParent, _, cx| view.open_parent(cx)))
            .on_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, window, cx| {
                let keys = &event.keystroke;
                if keys.modifiers.platform
                    || keys.modifiers.control
                    || keys.modifiers.alt
                    || view.branch_input_focused(window, cx)
                {
                    return;
                }
                match keys.key.as_str() {
                    "j" => view.step_file(1, cx),
                    "k" => view.step_file(-1, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .bg(colors.background)
            .child(header::header(self, window, cx))
            .children(strip::strip(self, cx))
            .child(files::body(self, cx))
    }
}
