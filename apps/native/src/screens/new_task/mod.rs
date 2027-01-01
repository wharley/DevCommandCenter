//! "Nova tarefa" (`NewTaskLaunchState`): pick a project and the task starts
//! there, in a protected worktree unless the person unticks it, bringing the
//! project's linked folders unless they say no. The desktop creates it (its
//! own creation, so its window shows it too); the new task then opens.

mod clone_account;
mod clone_rows;
mod conversation;
pub(crate) use clone_account::refusal;
#[cfg(test)]
mod tests;
mod view;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use dcc_core::application::linked_task::LinkedFolders;
use gpui::{Context, EventEmitter, SharedString};

use crate::data::desktop_api::{ApiError, CreateTaskRequest, CreatedTask, DesktopApi};
use crate::data::machines::Machine;
use crate::data::setup_report::{Description, Tone, creation_notice};
use crate::data::tasks::Project;
use crate::i18n::{Args, Translate};
use crate::ui::Toaster;

/// What the shell does after the screen acted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NewTaskEvent {
    /// The desktop created this task: open it with the composer focused.
    Created(String),
    /// "Abrir outro projeto…" (straight to the folder picker) or
    /// "Selecionar vários projetos…", in the screen's worktree choice.
    OpenProject { multi: bool, worktree: bool },
    /// The ✕ on a project: "Remover projeto", on the machine that has it
    /// (none for this Mac).
    RemoveProject {
        machine: Option<String>,
        project: Project,
    },
}

pub struct NewTaskView {
    projects: Vec<Project>,
    /// Linked folders per project (by repository id).
    linked: HashMap<String, LinkedFolders>,
    /// Per task: a protected worktree unless unticked (`useWorktree`).
    pub(crate) worktree: bool,
    pub(crate) include_linked: bool,
    /// The project whose task is being created.
    pub(crate) pending: Option<String>,
    pub(crate) menu_open: bool,
    /// The machines this DCC is paired with: where a task can also run.
    pub(crate) machines: Vec<Machine>,
    /// The machine the next task runs on; none is this computer.
    pub(crate) place: Option<String>,
    /// That machine's projects; `None` while they are read.
    pub(crate) remote: Option<Vec<Project>>,
    /// This computer's projects that machine lacks: "clonar na {máquina}".
    pub(crate) clonable: Vec<crate::data::machine_clone::Clonable>,
    /// Which account clones the one picked, or why none does.
    pub(crate) clone_note: Option<clone_account::CloneNote>,
    /// "Entrar em outra": the sign-in over the screen.
    entering: Option<clone_account::Entering>,
    /// Tests point the screen at a fake desktop.
    pub(crate) endpoint: Option<DesktopApi>,
    /// "Este Mac só como tela": tasks go to a machine, never here.
    pub(crate) screen_only: crate::data::screen_only::ScreenOnly,
    /// When each project's base was last fetched (by place and root).
    fetched: HashMap<(Option<String>, String), Instant>,
}

/// A project's base is fetched again only after this long.
const FETCH_EVERY: Duration = Duration::from_secs(5 * 60);

impl EventEmitter<NewTaskEvent> for NewTaskView {}

impl NewTaskView {
    pub fn new() -> Self {
        Self {
            projects: Vec::new(),
            linked: HashMap::new(),
            worktree: true,
            include_linked: true,
            pending: None,
            menu_open: false,
            machines: Vec::new(),
            place: None,
            remote: None,
            clonable: Vec::new(),
            clone_note: None,
            entering: None,
            endpoint: None,
            screen_only: Default::default(),
            fetched: HashMap::new(),
        }
    }

    /// The projects of the place chosen are listed (the screen opened, or
    /// "Onde" changed): each one's base is brought from its remote in the
    /// background, one at a time, by the computer that has it, so the task
    /// picked a moment later starts from the base as the remote has it.
    /// Creation never waits for it; a project fetched in the last minutes is
    /// skipped.
    pub fn fetch_bases(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let place = self.place.clone();
        let due: Vec<(String, String)> = self
            .projects()
            .iter()
            .filter(|project| !project.missing)
            .filter(|project| {
                self.fetched
                    .get(&(place.clone(), project.root_path.clone()))
                    .is_none_or(|at| now.duration_since(*at) >= FETCH_EVERY)
            })
            .map(|project| (project.root_path.clone(), project.base_branch.clone()))
            .collect();
        if due.is_empty() {
            return;
        }
        for (root, _) in &due {
            self.fetched.insert((place.clone(), root.clone()), now);
        }
        let endpoint = self.endpoint.clone();
        cx.background_executor()
            .spawn(async move {
                let Some(api) = endpoint.or_else(DesktopApi::load) else {
                    return;
                };
                let api = match &place {
                    Some(machine) => api.on_machine(machine),
                    None => api,
                };
                for (root, base) in due {
                    // A project offline or without a remote just keeps its
                    // last copy: nothing to tell the person here.
                    let _ = api.fetch_base(&root, &base);
                }
            })
            .detach();
    }

    /// The projects the sidebar lists, idea folders already out.
    pub fn set_projects(
        &mut self,
        projects: &[Project],
        linked: &HashMap<String, LinkedFolders>,
        cx: &mut Context<Self>,
    ) {
        if self.projects == projects && &self.linked == linked {
            return;
        }
        self.projects = projects.to_vec();
        self.linked = linked.clone();
        cx.notify();
    }

    /// The ✕: the menu closes and the sidebar asks to confirm.
    pub(crate) fn remove_project(&mut self, project: &Project, cx: &mut Context<Self>) {
        self.menu_open = false;
        cx.emit(NewTaskEvent::RemoveProject {
            machine: self.place.clone(),
            project: project.clone(),
        });
        cx.notify();
    }

    /// A machine has one more project: its list is read again if it shows.
    pub fn project_added(&mut self, machine: &str, cx: &mut Context<Self>) {
        if self.place.as_deref() == Some(machine) {
            self.read_place(machine.to_string(), cx);
        }
    }

    /// A machine's project was removed: it leaves the list at once, and the
    /// list is read again (it may be offered to clone there now). This Mac's
    /// come with the sidebar's own read.
    pub fn project_removed(
        &mut self,
        machine: Option<&str>,
        repository_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(machine) = machine.filter(|machine| self.place.as_deref() == Some(*machine))
        else {
            return;
        };
        if let Some(remote) = &mut self.remote {
            remote.retain(|project| project.id != repository_id);
        }
        cx.notify();
        self.read_place(machine.to_string(), cx);
    }

    /// The projects a task can start in: this computer's, or the chosen
    /// machine's (none while they are read).
    pub(crate) fn projects(&self) -> &[Project] {
        match (&self.place, &self.remote) {
            (None, _) => &self.projects,
            (Some(_), Some(remote)) => remote,
            (Some(_), None) => &[],
        }
    }

    /// The paired machines, read when the screen opens: "Onde" shows only
    /// when there is one.
    pub fn load_machines(&mut self, cx: &mut Context<Self>) {
        let endpoint = self.endpoint.clone();
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move {
                    let api = endpoint.or_else(DesktopApi::load)?;
                    let machines = api.machines().ok()?;
                    Some((machines, api.screen_only().unwrap_or_default()))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let (machines, screen_only) = read.unwrap_or_default();
                this.screen_only = screen_only;
                // A machine removed meanwhile is no place any more.
                if this
                    .place
                    .as_ref()
                    .is_some_and(|place| !machines.iter().any(|machine| &machine.id == place))
                {
                    this.place = None;
                    this.remote = None;
                }
                if this.machines != machines {
                    this.machines = machines;
                    cx.notify();
                }
                // Only a screen: the task goes to the machine chosen last.
                if this.screen_only.on && this.place.is_none() {
                    let machine = this
                        .screen_only
                        .machine
                        .clone()
                        .filter(|id| this.machines.iter().any(|machine| &machine.id == id))
                        .or_else(|| this.machines.first().map(|machine| machine.id.clone()));
                    if machine.is_some() {
                        this.set_place(machine, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// "Onde": this computer (`None`) or a machine, whose projects are read.
    pub(crate) fn set_place(&mut self, place: Option<String>, cx: &mut Context<Self>) {
        if self.place == place || self.busy() || (place.is_none() && self.screen_only.on) {
            return;
        }
        // The machine chosen last is where the next one goes.
        if self.screen_only.on && place != self.screen_only.machine {
            self.screen_only.machine = place.clone();
            let saved = self.screen_only.clone();
            let endpoint = self.endpoint.clone();
            cx.background_executor()
                .spawn(async move {
                    if let Some(api) = endpoint.or_else(DesktopApi::load) {
                        let _ = api.set_screen_only(&saved);
                    }
                })
                .detach();
        }
        self.place = place.clone();
        self.remote = None;
        self.clonable = Vec::new();
        self.clone_note = None;
        self.menu_open = false;
        cx.notify();
        let Some(machine) = place else {
            self.fetch_bases(cx);
            return;
        };
        self.read_place(machine, cx);
    }

    fn read_place(&mut self, machine: String, cx: &mut Context<Self>) {
        let endpoint = self.endpoint.clone();
        cx.spawn(async move |this, cx| {
            let asked = machine.clone();
            let read = cx
                .background_executor()
                .spawn(async move {
                    endpoint
                        .or_else(DesktopApi::load)
                        .ok_or(ApiError::DesktopClosed)?
                        .machine_place(&asked)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // Another place was picked while this one was read.
                if this.place.as_deref() != Some(machine.as_str()) {
                    return;
                }
                match read {
                    Ok(read) => {
                        this.remote = Some(read.projects);
                        this.clonable = read.clonable;
                        this.fetch_bases(cx);
                    }
                    Err(error) => {
                        this.place = None;
                        Toaster::error_with(
                            cx.t("newTask.where.unreachable"),
                            error.to_string(),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// "+N" when the project links folders and they come along.
    pub(crate) fn linked_badge(&self, project: &Project) -> Option<usize> {
        let count = self.linked_count(project);
        (count > 0 && self.include_linked).then_some(count)
    }

    pub(crate) fn any_linked(&self) -> bool {
        self.projects
            .iter()
            .any(|project| self.linked_count(project) > 0)
    }

    fn linked_count(&self, project: &Project) -> usize {
        self.linked
            .get(&project.id)
            .map_or(0, |linked| linked.paths.len())
    }

    pub(crate) fn open_project(&mut self, multi: bool, cx: &mut Context<Self>) {
        self.menu_open = false;
        cx.emit(NewTaskEvent::OpenProject {
            multi,
            worktree: self.worktree,
        });
        cx.notify();
    }

    pub(crate) fn busy(&self) -> bool {
        self.pending.is_some()
    }

    /// Starts a task in `project` with the screen's choices.
    pub fn select_project(&mut self, project: &Project, cx: &mut Context<Self>) {
        // No task starts in a folder that is gone.
        if project.missing {
            return;
        }
        let (worktree, include_linked) = (self.worktree, self.include_linked);
        self.create(project, worktree, include_linked, cx);
    }

    /// `handleQuickCreateTask`: also the sidebar's "+" on a project, which
    /// starts protected with the linked folders.
    pub fn create(
        &mut self,
        project: &Project,
        worktree: bool,
        include_linked_folders: bool,
        cx: &mut Context<Self>,
    ) {
        self.create_at(project, worktree, include_linked_folders, None, cx)
    }

    /// `create`, with the new worktree moved to `start_at` (a commit from
    /// "Histórico") before the task opens.
    pub fn create_at(
        &mut self,
        project: &Project,
        worktree: bool,
        include_linked_folders: bool,
        start_at: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let place = self.place.clone();
        self.create_in(
            place,
            project,
            worktree,
            include_linked_folders,
            start_at,
            cx,
        )
    }

    /// `create_at` where `place` says (a machine's project, by its own
    /// folder there), whatever "Onde" shows.
    pub fn create_in(
        &mut self,
        place: Option<String>,
        project: &Project,
        worktree: bool,
        include_linked_folders: bool,
        start_at: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.busy() {
            return;
        }
        self.clone_note = None;
        self.pending = Some(project.id.clone());
        self.menu_open = false;
        let request = CreateTaskRequest {
            project_id: project.project_id.clone(),
            workspace_root: project.root_path.clone(),
            base_branch: project.base_branch.clone(),
            worktree,
            include_linked_folders,
            bundle_name: cx.t("sidebar.newWorkspace").to_string(),
            name: None,
        };
        let endpoint = self.endpoint.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let api = endpoint
                        .or_else(DesktopApi::load)
                        .ok_or(ApiError::DesktopClosed)?;
                    let created = match &place {
                        Some(machine) => api.create_machine_task(machine, &request),
                        None => api.create_task(&request),
                    }?;
                    // "Nova tarefa daqui": the commit is in the task's own
                    // checkout, on its machine.
                    if let Some(sha) = start_at {
                        let there = match &place {
                            Some(machine) => api.on_machine(machine),
                            None => api.clone(),
                        };
                        there.git_start_at(&created.workspace_id, &sha)?;
                    }
                    Ok(created)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.pending = None;
                match result {
                    Ok(created) => {
                        notify(&created, false, cx);
                        cx.emit(NewTaskEvent::Created(created.workspace_id));
                    }
                    Err(ApiError::DesktopClosed) => {
                        Toaster::error(cx.t("native.desktopClosed"), cx)
                    }
                    Err(error) => Toaster::error_with(
                        cx.t("workspaceDialog.toastCreateError"),
                        error.to_string(),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// "clonar na {máquina}": the machine clones the project, then the task
    /// starts there.
    fn clone_on_machine(
        &mut self,
        project: &crate::data::machine_clone::Clonable,
        cx: &mut Context<Self>,
    ) {
        let Some(machine) = self.place.clone() else {
            return;
        };
        if self.busy() {
            return;
        }
        self.pending = Some(project.project.id.clone());
        self.menu_open = false;
        let endpoint = self.endpoint.clone();
        let project = project.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    endpoint
                        .or_else(DesktopApi::load)
                        .ok_or(ApiError::DesktopClosed)?
                        .clone_on_machine(&machine, &project)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.pending = None;
                this.clone_note = None;
                match result {
                    Ok(created) => {
                        notify(&created, true, cx);
                        cx.emit(NewTaskEvent::Created(created.workspace_id));
                    }
                    Err(ApiError::DesktopClosed) => {
                        Toaster::error(cx.t("native.desktopClosed"), cx)
                    }
                    Err(error) => Toaster::error_with(
                        cx.t("workspaceDialog.toastCreateError"),
                        error.to_string(),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Default for NewTaskView {
    fn default() -> Self {
        Self::new()
    }
}

/// `notifyWorkspaceCreationResult`: created, with how its setup went.
pub(crate) fn notify(created: &CreatedTask, clone: bool, cx: &mut gpui::App) {
    let notice = creation_notice(&created.setup_report, &created.setup_hints, clone);
    let title = cx.t(notice.title_key);
    let description: Option<SharedString> =
        notice.description.map(|description| match description {
            Description::Key { key, commands } => {
                cx.t_with(key, &Args::default().with("commands", commands))
            }
            Description::Text(text) => text.into(),
        });
    match (notice.tone, description) {
        (Tone::Success, None) => Toaster::success(title, cx),
        (Tone::Success, Some(description)) => Toaster::success_with(title, description, cx),
        (Tone::Warning, description) => {
            Toaster::warning_with(title, description.unwrap_or_default(), cx)
        }
        (Tone::Error, Some(description)) => Toaster::error_with(title, description, cx),
        (Tone::Error, None) => Toaster::error(title, cx),
    }
}
