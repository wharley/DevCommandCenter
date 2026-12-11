//! The workbench stage (`stageContent` in `WorkspacePanel`): content opened
//! over the conversation, in a tab strip whose first tab is the Chat. The
//! conversation stays mounted underneath; the Chat tab shrinks the stage to
//! its strip, with the agent's work and an unread reply marked on it. Esc
//! goes back to the Chat. The content is a change's diff, opened from
//! "Mudanças" (`WorkspaceEditorSurface`, side by side for a modified file),
//! or files in tabs (`FileTabsSurface`).

mod code_lists;
mod commit;
mod diagram;
mod dialogs;
mod files;
mod html_block;
mod html_tab;
mod html_view;
mod image;
mod image_copy;
mod image_diff;
mod navigation;
mod pdf_view;
pub(crate) mod problems_view;
mod references_view;
mod remote_file;
mod review;
mod review_view;
mod save;
mod session;
mod source_lines;
mod view;

#[cfg(test)]
mod code_lists_tests;
#[cfg(test)]
mod diagram_tests;
#[cfg(test)]
mod html_block_tests;
#[cfg(test)]
mod html_tests;
#[cfg(test)]
mod tests;

use dcc_core::domain::workspace_git::WorkspaceGitPreviewScope;
use gpui::{
    AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, Subscription, Task, Window,
    actions,
};

use crate::screens::annotation::AnnotationRequest;
use crate::screens::diff_view::{DiffView, DiffViewEvent};
use crate::ui::tab_strip::TabStripState;

actions!(stage, [ShowChat, Save]);

const CONTEXT: &str = "Stage";

pub fn bind_keys(cx: &mut gpui::App) {
    review_view::bind_keys(cx);
    code_lists::bind_keys(cx);
    cx.bind_keys([
        gpui::KeyBinding::new("escape", ShowChat, Some(CONTEXT)),
        gpui::KeyBinding::new("cmd-s", Save, Some(CONTEXT)),
    ]);
}

/// What an unsaved-changes question is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Discard {
    Tab(usize),
    All,
    /// A diff opening in place of the files.
    ForDiff(Box<DiffRequest>),
}

/// The disk moved on under an edit (`ReconcileDialog`).
pub(crate) struct Reconcile {
    pub path: String,
    pub name: String,
    pub disk: String,
    pub mine: String,
    pub view: Entity<crate::screens::file_view::FileView>,
    pub diff: Entity<DiffView>,
}

/// A change to show (`WorkspaceGitPreviewSelection`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffRequest {
    pub root: String,
    pub path: String,
    pub name: String,
    pub status: String,
    pub scope: WorkspaceGitPreviewScope,
    /// The branch's base, for a committed change.
    pub base: Option<String>,
    /// Opened from "Mudanças" (`gitDiffExpanded`): closing goes back there.
    pub from_changes: bool,
    /// The pull request's conversations on the file, when it has some.
    pub review: Option<ReviewRequest>,
}

pub use image::format_bytes;
pub use review::ReviewRequest;
#[cfg(test)]
pub(crate) use files::FileLoad;

pub(crate) enum DiffLoad {
    Loading(#[allow(dead_code)] Task<()>),
    Ready(Entity<DiffView>),
    /// A changed picture: its versions to look at, not its bytes as text.
    Image {
        before: Option<Entity<image::ImageView>>,
        after: Option<Entity<image::ImageView>>,
    },
    /// A changed PDF: its versions' pages.
    Pdf {
        before: Option<Entity<pdf_view::PdfView>>,
        after: Option<Entity<pdf_view::PdfView>>,
    },
    /// Another binary: what it is and its sizes.
    Binary {
        before: Option<u64>,
        after: Option<u64>,
    },
    Failed(String),
}

pub(crate) struct StageDiff {
    pub request: DiffRequest,
    pub load: DiffLoad,
    /// The theme it was colored for.
    dark: bool,
    pub(crate) review: Option<review::StageReview>,
    _annotate: Option<Subscription>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StageEvent {
    /// The content closed; back to "Mudanças" when it was opened from there.
    Closed { to_changes: bool },
    /// Code picked in the diff or a file, for the agent.
    Annotate(AnnotationRequest),
    /// A review conversation for the agent: sent, or into the composer.
    ThreadToAgent {
        annotation: dcc_core::domain::code_annotation::CodeAnnotation,
        instruction: String,
        send: bool,
    },
    /// "Abrir filha" in the Session tab.
    OpenSession(String),
    /// What the commit on the stage asks of the window.
    Commit(crate::screens::commit_view::CommitViewEvent),
    /// What an open file's blame asks of the window.
    Blame(crate::screens::file_view::BlameEvent),
}

pub struct Stage {
    pub(crate) diff: Option<StageDiff>,
    /// Or the open files (one or the other: opening one replaces the other).
    pub(crate) files: Option<files::FileTabs>,
    /// Or the "Sessão" tab (`SessionStageSurface`).
    pub(crate) session: Option<session::StageSession>,
    /// Or a reply's diagram ("Abrir no palco").
    pub(crate) diagram: Option<diagram::StageDiagram>,
    /// Or a reply's HTML block as a page ("Visualizar").
    pub(crate) html_block: Option<html_block::StageHtmlBlock>,
    /// Or a commit from "Histórico".
    pub(crate) commit: Option<commit::StageCommit>,
    /// The Chat tab is in front (the stage shows only its strip).
    pub(crate) chat_active: bool,
    /// The agent finished while the content was in front.
    pub(crate) chat_unread: bool,
    pub(crate) agent_working: bool,
    /// The face of the agent the task belongs to, on the Chat tab.
    pub(crate) chat_agent: Option<dcc_core::domain::agent::AgentAvatar>,
    pub(crate) strip: TabStripState,
    focus: FocusHandle,
    /// "Descartar alterações não salvas?" waiting for an answer.
    pub(crate) discard: Option<Discard>,
    pub(crate) reconcile: Option<Reconcile>,
    /// The editor takes the focus at the next frame (a file just read).
    pub(crate) focus_editor: bool,
    /// The desktop to save through (tests point it elsewhere).
    pub(crate) endpoint: Option<crate::data::desktop_api::DesktopApi>,
    /// The task on screen, to ask its machine for a file by.
    pub(crate) remote_task: Option<String>,
    /// The database the branch's base is read from (tests use their own).
    pub(crate) db_path: std::path::PathBuf,
    _save: Option<Task<()>>,
}

impl EventEmitter<StageEvent> for Stage {}

impl Focusable for Stage {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Stage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            diff: None,
            files: None,
            session: None,
            diagram: None,
            html_block: None,
            commit: None,
            chat_active: false,
            chat_unread: false,
            agent_working: false,
            chat_agent: None,
            strip: TabStripState::default(),
            focus: cx.focus_handle(),
            discard: None,
            reconcile: None,
            focus_editor: false,
            endpoint: None,
            remote_task: None,
            db_path: crate::data::loader::database_path(),
            _save: None,
        }
    }

    /// Something is on the stage.
    pub fn has_content(&self) -> bool {
        self.diff.is_some()
            || self.files.is_some()
            || self.session.is_some()
            || self.diagram.is_some()
            || self.html_block.is_some()
            || self.commit.is_some()
    }

    pub fn chat_active(&self) -> bool {
        self.chat_active
    }

    /// The change on the stage (its row is marked in "Mudanças").
    pub fn open_diff_path(&self) -> Option<(&WorkspaceGitPreviewScope, &str)> {
        self.diff
            .as_ref()
            .map(|diff| (&diff.request.scope, diff.request.path.as_str()))
    }

    /// A new request brings the content forward (`stageRequestKey`).
    pub fn open_diff(&mut self, request: DiffRequest, window: &mut Window, cx: &mut Context<Self>) {
        // Unsaved files ask before the diff takes their place.
        let dirty = self
            .files
            .as_ref()
            .is_some_and(|tabs| tabs.files.iter().any(|file| file.is_dirty(cx)));
        if dirty {
            self.discard = Some(Discard::ForDiff(Box::new(request)));
            cx.notify();
            return;
        }
        self.replace_with_diff(request, window, cx);
    }

    pub(crate) fn replace_with_diff(
        &mut self,
        request: DiffRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.files = None;
        self.session = None;
        self.diagram = None;
        self.html_block = None;
        self.commit = None;
        self.chat_active = false;
        let dark = cx.theme_dark();
        let review = request
            .review
            .clone()
            .map(|source| self.new_review(source, window, cx));
        self.load(request, dark, review, cx);
        if self.review().is_some() {
            self.follow_review(cx);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Reads the diff again (the PR's or the local one), its review kept.
    pub(crate) fn reload_diff(&mut self, cx: &mut Context<Self>) {
        let Some(diff) = self.diff.take() else {
            return;
        };
        let dark = cx.theme_dark();
        self.load(diff.request, dark, diff.review, cx);
        cx.notify();
    }

    fn load(
        &mut self,
        request: DiffRequest,
        dark: bool,
        review: Option<review::StageReview>,
        cx: &mut Context<Self>,
    ) {
        self.diff = Some(StageDiff {
            request: request.clone(),
            load: DiffLoad::Loading(Task::ready(())),
            dark,
            review,
            _annotate: None,
        });
        let Some((scope, status, base)) = self.content_params() else {
            return;
        };
        let read = request;
        // A task on another machine: its git reads the two versions.
        let remote = remote_file::RemoteSource::of(
            &read.root,
            self.remote_task.as_deref(),
            self.endpoint.clone(),
            cx,
        );
        let task = cx.spawn(async move |this, cx| {
            let path = read.path.clone();
            let root = read.root.clone();
            let content = cx
                .background_executor()
                .spawn(async move {
                    use crate::screens::file_preview::{ChangePreview, classify};
                    if let Some(remote) = remote {
                        return remote
                            .preview(&read.path, &status, &scope, base.as_deref())
                            .map(|(original, modified, inline)| ChangePreview::Text {
                                original,
                                modified,
                                inline,
                            });
                    }
                    dcc_infra::workspace_file_preview::file_preview_bytes(
                        &read.root,
                        &read.path,
                        &status,
                        &scope,
                        base.as_deref(),
                    )
                    .map(|(original, modified, inline)| {
                        classify(&read.path, original, modified, inline)
                    })
                })
                .await;
            let _ = this.update(cx, |stage, cx| {
                let Some(diff) = stage.diff.as_mut().filter(|diff| diff.request.path == path)
                else {
                    return;
                };
                use crate::screens::file_preview::ChangePreview;
                diff.load = match content {
                    Ok(ChangePreview::Image { before, after }) => DiffLoad::Image {
                        before: before
                            .map(|image| cx.new(|cx| image::ImageView::from_image(image, cx))),
                        after: after
                            .map(|image| cx.new(|cx| image::ImageView::from_image(image, cx))),
                    },
                    Ok(ChangePreview::Pdf { before, after }) => {
                        let on_disk = std::path::Path::new(&root).join(&path);
                        DiffLoad::Pdf {
                            before: before
                                .map(|bytes| cx.new(|cx| pdf_view::PdfView::new(bytes, None, cx))),
                            after: after.map(|bytes| {
                                cx.new(|cx| pdf_view::PdfView::new(bytes, Some(on_disk), cx))
                            }),
                        }
                    }
                    Ok(ChangePreview::Binary { before, after }) => {
                        DiffLoad::Binary { before, after }
                    }
                    // `diffStyle: inline ? "unified" : "split"`: added, removed and
                    // new files read as one column, a modified one side by side.
                    Ok(ChangePreview::Text {
                        original,
                        modified,
                        inline,
                    }) => {
                        let view = cx.new(|cx| {
                            if inline {
                                DiffView::new(path.clone(), original, modified, dark, cx)
                            } else {
                                DiffView::side_by_side(path.clone(), original, modified, dark, cx)
                            }
                            .annotatable()
                        });
                        diff._annotate =
                            Some(cx.subscribe(&view, |stage, _, event: &DiffViewEvent, cx| {
                                match event {
                                    DiffViewEvent::Annotate(request) => {
                                        cx.emit(StageEvent::Annotate(request.clone()))
                                    }
                                    // A callout opens its conversation where it is.
                                    DiffViewEvent::OpenMark(id) => {
                                        stage.open_thread(id.clone(), false, cx)
                                    }
                                }
                            }));
                        DiffLoad::Ready(view)
                    }
                    Err(error) => DiffLoad::Failed(error),
                };
                stage.review_changed(cx);
                cx.notify();
            });
        });
        if let Some(diff) = self.diff.as_mut() {
            diff.load = DiffLoad::Loading(task);
        }
    }

    /// A diff colored for the other theme is read again.
    pub(crate) fn follow_theme(&mut self, cx: &mut Context<Self>) {
        let dark = cx.theme_dark();
        if self.diff.as_ref().is_some_and(|diff| diff.dark != dark) {
            self.reload_diff(cx);
        }
    }

    /// The tab's X (`onCloseSurface`).
    pub fn close(&mut self, cx: &mut Context<Self>) {
        let session = self.session.take().is_some()
            | self.diagram.take().is_some()
            | self.html_block.take().is_some()
            | self.commit.take().is_some();
        let to_changes = match (self.diff.take(), self.files.take()) {
            (Some(diff), _) => diff.request.from_changes,
            (None, Some(_)) => false,
            (None, None) if session => false,
            (None, None) => return,
        };
        self.chat_active = false;
        self.chat_unread = false;
        cx.emit(StageEvent::Closed { to_changes });
        cx.notify();
    }

    /// Another task: the stage starts empty.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if self.diff.take().is_some()
            | self.files.take().is_some()
            | self.session.take().is_some()
            | self.diagram.take().is_some()
            | self.html_block.take().is_some()
            | self.commit.take().is_some()
        {
            self.chat_active = false;
            self.chat_unread = false;
            cx.notify();
        }
    }

    pub fn show_chat(&mut self, cx: &mut Context<Self>) {
        if self.has_content() && !self.chat_active {
            self.chat_active = true;
            self.chat_unread = false;
            cx.notify();
        }
    }

    pub fn show_content(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat_active {
            self.chat_active = false;
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// The agent's turn: one that ends behind the content marks the Chat tab.
    pub fn set_agent_working(&mut self, working: bool, cx: &mut Context<Self>) {
        if self.agent_working == working {
            return;
        }
        if self.agent_working && !working && !self.chat_active && self.has_content() {
            self.chat_unread = true;
        }
        self.agent_working = working;
        cx.notify();
    }

    pub fn set_chat_agent(
        &mut self,
        face: Option<dcc_core::domain::agent::AgentAvatar>,
        cx: &mut Context<Self>,
    ) {
        if self.chat_agent != face {
            self.chat_agent = face;
            cx.notify();
        }
    }
}

trait ThemeDark {
    fn theme_dark(&self) -> bool;
}

impl<T> ThemeDark for Context<'_, T> {
    fn theme_dark(&self) -> bool {
        use crate::theme::{ActiveTheme, Appearance};
        self.theme().appearance == Appearance::Dark
    }
}

#[cfg(test)]
#[path = "review_tests.rs"]
mod review_tests;
