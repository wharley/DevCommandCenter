//! Project notes on screen (`NotesWorkspace`): the page beside
//! the rail (`page.rs`) with the notes listed and the picked one written in
//! place (`detail.rs`), and deleting them. Over a task a note is a balloon
//! (`balloons.rs`); entering a task brings its notes' balloons back.

mod balloon;
#[cfg(test)]
mod balloon_tests;
mod balloon_view;
mod balloons;
mod completion;
#[cfg(test)]
mod completion_tests;
mod delete;
mod detail;
mod page;
mod palette;
#[cfg(all(test, target_os = "macos"))]
mod picture_tests;
mod row;
#[cfg(test)]
mod tests;

pub use page::NotesPage;

use gpui::{
    AppContext, Context, Entity, EventEmitter, Render, Subscription, Window, div, prelude::*,
};

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::data::note_balloons::{BalloonScope, FloatingState, Positions, read_positions};
use crate::data::notes::{CreateProjectNote, NotesStore, ProjectNote};
use crate::i18n::Translate;
use crate::ui::Toaster;
use crate::ui::text_input::{TextInput, TextInputEvent};

/// `[...context].length > 12_000`
const CONTEXT_LIMIT: usize = 12_000;
/// Balloons kept open besides the one just shown.
const OTHER_BALLOONS: usize = 3;

/// `NotesScope`: the task on screen, where a new note comes from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotesScope {
    pub project_id: String,
    pub project_name: String,
    pub workspace_id: Option<String>,
    pub session_id: Option<String>,
    pub task_title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteProject {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusFilter {
    #[default]
    Open,
    Completed,
}

impl StatusFilter {
    pub fn key(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Completed => "completed",
        }
    }
}

pub enum NotesEvent {
    /// The page is needed (a new note with no project to go to).
    OpenPage,
    /// Back to the task: a note of the page became its balloon.
    ClosePage,
    /// The open notes' count changed (the sidebar's badge).
    Count(usize),
    /// "Adicionar à conversa atual": the note's text for the composer.
    Use(String),
    /// "Criar tarefa" from this note (not linked yet).
    CreateTask(Box<ProjectNote>),
}

pub struct NotesWorkspace {
    pub store: Entity<NotesStore>,
    pub open: bool,
    pub scope: Option<NotesScope>,
    pub projects: Vec<NoteProject>,
    pub status: StatusFilter,
    /// `None`: every project.
    pub project_filter: Option<String>,
    /// A conversation's title; `None`: every one.
    pub conversation_filter: Option<String>,
    pub search: Entity<TextInput>,
    /// The note picked on the page, and its fields while the page shows.
    pub selected: Option<String>,
    editor: Option<detail::Editor>,
    /// The task's project the page last started on.
    started_on: Option<Option<String>>,
    /// The balloons open and where, oldest first.
    pub floating: Vec<(String, FloatingState)>,
    /// Every balloon's last place, open or not.
    pub saved: Positions,
    /// Where `saved` is kept (none under test unless given).
    pub positions_path: Option<PathBuf>,
    /// Closed on this visit to the task.
    pub dismissed: HashSet<String>,
    /// The task the balloons were last restored for.
    pub last_scope: Option<Option<BalloonScope>>,
    pub balloons: HashMap<String, (Entity<balloon::NoteBalloon>, Subscription)>,
    /// Balloons waiting for the window to be made.
    pending_balloons: Vec<(String, FloatingState, Option<gpui::SharedString>)>,
    pub dragging: Option<balloons::Drag>,
    pub viewport_width: f32,
    persist: Option<gpui::Task<()>>,
    /// The balloon whose title takes the focus.
    pub focus_note: Option<String>,
    /// Waiting for "Excluir".
    pub delete_ids: Vec<String>,
    pub busy: bool,
    pub creating: bool,
    /// Tasks just completed: their linked notes ask to be completed.
    pub completion_task_ids: Vec<String>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<NotesEvent> for NotesWorkspace {}

/// `filtered`: the status, project and conversation, then the search over
/// the title, text, context and conversation.
pub fn filtered<'a>(
    notes: &'a [ProjectNote],
    status: StatusFilter,
    project: Option<&str>,
    conversation: Option<&str>,
    search: &str,
) -> Vec<&'a ProjectNote> {
    let search = search.to_lowercase();
    notes
        .iter()
        .filter(|note| {
            note.status == status.key()
                && project.is_none_or(|project| note.project_id == project)
                && conversation.is_none_or(|title| note.source_task_title == title)
                && format!(
                    "{} {} {} {}",
                    note.title, note.content, note.context_snapshot, note.source_task_title
                )
                .to_lowercase()
                .contains(&search)
        })
        .collect()
}

/// The conversations notes came from, under the project filter, first seen first.
pub fn conversations(notes: &[ProjectNote], project: Option<&str>) -> Vec<String> {
    let mut seen = Vec::new();
    for note in notes {
        if project.is_none_or(|project| note.project_id == project)
            && !note.source_task_title.is_empty()
            && !seen.contains(&note.source_task_title)
        {
            seen.push(note.source_task_title.clone());
        }
    }
    seen
}

impl NotesWorkspace {
    pub fn new(store: Entity<NotesStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = cx.t("notes.search");
        let search = cx.new(|cx| TextInput::new(window, cx).with_placeholder(placeholder));
        let subscriptions = vec![
            cx.subscribe(&search, |workspace, _, event, cx| {
                if matches!(event, TextInputEvent::Changed) {
                    workspace.reselect(cx);
                }
            }),
            cx.observe(&store, |workspace, store, cx| {
                cx.emit(NotesEvent::Count(store.read(cx).open_count()));
                workspace.restore_balloons(cx);
                cx.notify();
            }),
        ];
        store.update(cx, |store, cx| store.load(cx));
        Self {
            store,
            open: false,
            scope: None,
            projects: Vec::new(),
            status: StatusFilter::Open,
            project_filter: None,
            conversation_filter: None,
            search,
            selected: None,
            editor: None,
            started_on: None,
            floating: Vec::new(),
            saved: Positions::new(),
            positions_path: None,
            dismissed: HashSet::new(),
            last_scope: None,
            balloons: HashMap::new(),
            pending_balloons: Vec::new(),
            dragging: None,
            viewport_width: f32::from(window.viewport_size().width),
            persist: None,
            focus_note: None,
            delete_ids: Vec::new(),
            busy: false,
            creating: false,
            completion_task_ids: Vec::new(),
            _subscriptions: subscriptions,
        }
    }

    /// The balloons' places kept in `path` (`dcc.notes.positions.v1`).
    pub fn with_positions(mut self, path: PathBuf) -> Self {
        self.saved = read_positions(&path);
        self.positions_path = Some(path);
        self
    }

    /// The task on screen and the projects, from the shell.
    pub fn set_context(
        &mut self,
        scope: Option<NotesScope>,
        projects: Vec<NoteProject>,
        cx: &mut Context<Self>,
    ) {
        let moved = self.scope != scope;
        self.scope = scope;
        self.projects = projects;
        if moved {
            self.restore_balloons(cx);
        }
        cx.notify();
    }

    /// The page came on screen: the notes are read again, on the task's
    /// project. Coming back from the same one finds the filters as left.
    pub fn enter_page(&mut self, cx: &mut Context<Self>) {
        if self.open {
            return;
        }
        let project = self.scope.as_ref().map(|scope| scope.project_id.clone());
        if self.started_on.as_ref() != Some(&project) {
            self.project_filter = project.clone();
            self.conversation_filter = None;
            self.selected = None;
            self.started_on = Some(project);
        }
        // The page writes the same notes: the balloons' fields start over after it.
        for id in self.balloons.keys().cloned().collect::<Vec<_>>() {
            self.store.update(cx, |store, cx| store.flush(&id, cx));
        }
        self.balloons.clear();
        self.pending_balloons.clear();
        self.open = true;
        self.store.update(cx, |store, cx| store.load(cx));
        cx.notify();
    }

    pub fn leave_page(&mut self, cx: &mut Context<Self>) {
        if self.open {
            self.drop_editor(cx);
            self.open = false;
            self.sync_balloons(cx);
        }
    }

    /// The notes' projects and the app's, each once.
    pub fn all_projects(&self, cx: &gpui::App) -> Vec<NoteProject> {
        let mut all: Vec<NoteProject> = Vec::new();
        let notes = self.store.read(cx).notes.iter().map(|note| NoteProject {
            id: note.project_id.clone(),
            name: note.project_name.clone(),
        });
        for project in notes.chain(self.projects.iter().cloned()) {
            match all.iter_mut().find(|known| known.id == project.id) {
                Some(known) => *known = project,
                None => all.push(project),
            }
        }
        all
    }

    pub fn set_status(&mut self, status: StatusFilter, cx: &mut Context<Self>) {
        self.status = status;
        self.reselect(cx);
    }

    pub fn set_project_filter(&mut self, project: Option<String>, cx: &mut Context<Self>) {
        self.project_filter = project;
        self.conversation_filter = None;
        self.reselect(cx);
    }

    pub fn set_conversation_filter(&mut self, title: Option<String>, cx: &mut Context<Self>) {
        self.conversation_filter = title;
        self.reselect(cx);
    }

    /// `show`: its balloon in front (with three others at most).
    pub fn show(&mut self, id: &str, cx: &mut Context<Self>) {
        self.leave_page(cx);
        self.focus_note = Some(id.to_string());
        self.dismissed.remove(id);
        self.floating.retain(|(open, _)| open != id);
        let extra = self.floating.len().saturating_sub(OTHER_BALLOONS);
        self.floating.drain(..extra);
        let state = self.place_for(id, self.floating.len());
        self.floating.push((id.to_string(), state));
        self.places_changed(cx);
        self.sync_balloons(cx);
    }

    /// `close`: the balloon goes for this visit; the note stays.
    pub fn close_balloon(&mut self, id: &str, cx: &mut Context<Self>) {
        self.dismissed.insert(id.to_string());
        if let Some((_, state)) = self.floating.iter().find(|(open, _)| open == id) {
            self.saved.insert(id.to_string(), *state);
        }
        self.floating.retain(|(open, _)| open != id);
        self.sync_balloons(cx);
        self.places_changed(cx);
    }

    /// `create`: in the filter's project while the page shows, else the task's.
    pub fn create(&mut self, context: String, cx: &mut Context<Self>) {
        if self.creating {
            return;
        }
        let scope = self.scope.clone();
        let wanted = if self.open && self.project_filter.is_some() {
            self.project_filter.clone()
        } else {
            scope.as_ref().map(|scope| scope.project_id.clone())
        };
        let Some(project) = self
            .projects
            .iter()
            .find(|project| Some(&project.id) == wanted.as_ref())
            .cloned()
        else {
            if !self.open {
                cx.emit(NotesEvent::OpenPage);
            }
            Toaster::info(cx.t("notes.chooseProject"), cx);
            return;
        };
        if context.chars().count() > CONTEXT_LIMIT {
            Toaster::error(cx.t("notes.contextTooLong"), cx);
            return;
        }
        let same = scope.filter(|scope| scope.project_id == project.id);
        let input = CreateProjectNote {
            project_id: project.id.clone(),
            project_name: project.name.clone(),
            title: String::new(),
            content: String::new(),
            context_snapshot: if same.is_some() {
                context
            } else {
                String::new()
            },
            source_session_id: same.as_ref().and_then(|scope| scope.session_id.clone()),
            source_workspace_id: same.as_ref().and_then(|scope| scope.workspace_id.clone()),
            source_task_title: same
                .as_ref()
                .map(|scope| scope.task_title.chars().take(300).collect())
                .unwrap_or_default(),
        };
        self.creating = true;
        cx.notify();
        let created = self.store.update(cx, |store, cx| store.create(input, cx));
        cx.spawn(async move |this, cx| {
            let note = created.await;
            let _ = this.update(cx, |workspace, cx| {
                workspace.creating = false;
                match note {
                    // On the page it opens beside the list, on "Abertas".
                    Ok(note) if workspace.open => {
                        workspace.status = StatusFilter::Open;
                        workspace.conversation_filter = None;
                        if !workspace.search.read(cx).text().is_empty() {
                            workspace
                                .search
                                .update(cx, |search, cx| search.set_text("", cx));
                        }
                        workspace.focus_note = Some(note.id.clone());
                        workspace.select_note(&note.id, cx);
                    }
                    Ok(note) => workspace.show(&note.id, cx),
                    Err(_) => Toaster::error(cx.t("notes.createError"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn ask_delete(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        self.delete_ids = ids;
        cx.notify();
    }

    pub fn cancel_delete(&mut self, cx: &mut Context<Self>) {
        if !self.busy {
            self.delete_ids.clear();
            cx.notify();
        }
    }

    pub fn confirm_delete(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.delete_ids.is_empty() {
            return;
        }
        self.busy = true;
        cx.notify();
        let ids = self.delete_ids.clone();
        let gone = self
            .store
            .update(cx, |store, cx| store.remove(ids.clone(), cx));
        cx.spawn(async move |this, cx| {
            let gone = gone.await;
            let _ = this.update(cx, |workspace, cx| {
                workspace.busy = false;
                match gone {
                    Ok(()) => {
                        for id in &ids {
                            workspace.close_balloon(id, cx);
                        }
                        workspace.delete_ids.clear();
                    }
                    Err(_) => Toaster::error(cx.t("notes.deleteError"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for NotesWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let balloons = if self.open {
            Vec::new()
        } else {
            self.balloons_layer(window, cx)
        };
        div()
            .absolute()
            .inset_0()
            .children(balloons)
            .children(self.delete_dialog(cx))
            .children(self.completion_dialog(cx))
    }
}
