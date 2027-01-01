//! The quick composer (`docs/mockups/quick-composer.html`, local): over any
//! app, a prompt becomes a new task where the person says, on this computer
//! or a paired machine, with the choices of "Nova tarefa". Its launch keeps
//! the desktop's journal step by step; an interrupted one says so, keeps the
//! prompt and waits for the person before another goes. The composer is the
//! app's own, in quick mode (its send comes here).

mod chooser;
mod no_project;
mod notices;
mod place;
#[cfg(test)]
mod tests;
mod view;

use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use dcc_core::application::linked_task::LinkedFolders;
use gpui::{AppContext, Context, Entity, FocusHandle, Focusable, Subscription, Task, Window};

use crate::data::conversation::ThreadStart;
use crate::data::desktop_api::DesktopApi;
use crate::data::machine_clone::MachinePlace;
use crate::data::machine_places;
use crate::data::machines::{Machine, machine_path};
use crate::data::quick_composer::{
    DesktopSteps, Envelope, Launch, Request, Steps, Turn, execute, launch_of,
};
use crate::data::quick_selection::Selection;
use crate::data::screen_only::ScreenOnly;
use crate::data::tasks::Project;
use crate::i18n::Translate;
use crate::screens::composer::{Composer, ComposerEvent, ComposerSession, QuickTurn};
use crate::screens::float_chat::Seed;

pub use view::{HEIGHT, WIDTH};

/// The composer's one draft, whatever project it is pointed at: choosing
/// another place never loses what was written.
const DRAFT: &str = "quick-composer";

pub enum QuickComposerEvent {
    /// Esc or ✕: the window goes.
    Close,
    /// The task is on its way: its conversation takes the window's place.
    Launched(Box<Seed>),
    /// "Abrir tarefa": the main window, on the launch's task.
    OpenTask {
        workspace_id: Option<String>,
        session_id: Option<String>,
    },
}

/// The projects of the machine picked.
pub enum Remote {
    Reading,
    Read(MachinePlace),
    Failed,
}

pub(crate) struct Destination {
    pub project: Project,
    pub api: DesktopApi,
}

pub struct QuickComposer {
    pub api: Option<DesktopApi>,
    pub db_path: PathBuf,
    pub selection_path: Option<PathBuf>,
    pub selection: Selection,
    /// "Sem projeto" stands because there is nothing else here, not by
    /// choice: the first project takes its place.
    only_conversation: bool,
    /// This computer's.
    pub projects: Vec<Project>,
    pub linked: HashMap<String, LinkedFolders>,
    pub machines: Vec<Machine>,
    pub screen_only: ScreenOnly,
    pub remote: Remote,
    pub loading: bool,
    pub error: Option<String>,
    pub launch: Option<Launch>,
    /// The interrupted launch the person checked.
    pub reviewed: Option<String>,
    pub busy: bool,
    /// The remote being asked who clones it.
    pub asking: Option<String>,
    /// Why the machine does not clone the project picked.
    pub refused: Option<String>,
    pub chooser: Option<chooser::Chooser>,
    /// The Worktree menu is open.
    pub mode_open: bool,
    /// `loadSequence`: an older read never lands over a newer one.
    load_sequence: u64,
    pub composer: Entity<Composer>,
    focus: FocusHandle,
    /// The height the window was last given.
    fitted: Rc<Cell<f32>>,
    _composer: Subscription,
    _composer_changes: Subscription,
    _reach: Task<()>,
}

impl gpui::EventEmitter<QuickComposerEvent> for QuickComposer {}

impl Focusable for QuickComposer {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl QuickComposer {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let composer = cx.new(|cx| {
            let mut composer = Composer::new(window, cx);
            composer.quick = true;
            composer
                .input
                .update(cx, |input, _| input.set_plain_chips());
            composer
        });
        let events = cx.subscribe_in(&composer, window, |quick, _, event, window, cx| {
            if let ComposerEvent::QuickSubmit(turn) = event {
                quick.submit((**turn).clone(), window, cx);
            }
        });
        // A menu of its own opened or closed: the window makes room.
        let changes = cx.observe(&composer, |_, _, cx| cx.notify());
        let selection_path =
            (!cfg!(test)).then(|| crate::prefs::native_file("quick-composer.json"));
        let selection = selection_path
            .as_deref()
            .map(Selection::load)
            .unwrap_or_default();
        let mut quick = Self {
            api: if cfg!(test) { None } else { DesktopApi::load() },
            db_path: if cfg!(test) {
                PathBuf::from("/nonexistent/database.sqlite")
            } else {
                crate::data::loader::database_path()
            },
            selection_path,
            selection,
            only_conversation: false,
            projects: Vec::new(),
            linked: HashMap::new(),
            machines: Vec::new(),
            screen_only: ScreenOnly::default(),
            remote: Remote::Reading,
            loading: true,
            error: None,
            launch: None,
            reviewed: None,
            busy: false,
            asking: None,
            refused: None,
            chooser: None,
            mode_open: false,
            load_sequence: 0,
            composer,
            focus: cx.focus_handle(),
            fitted: Default::default(),
            _composer: events,
            _composer_changes: changes,
            _reach: Self::follow_reach(window, cx),
        };
        // A machine's project is kept whole: ready before any list is read.
        quick.point_composer(cx);
        quick.focus_text(window, cx);
        quick.refresh(window, cx);
        quick
    }

    /// The machine may go away or come back while the window is open.
    fn follow_reach(window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        if cfg!(test) {
            return Task::ready(());
        }
        cx.spawn_in(window, async move |this, cx| {
            let mut seen = machine_places::generation();
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let now = machine_places::generation();
                if now == seen {
                    continue;
                }
                seen = now;
                let went = this.update_in(cx, |quick, window, cx| {
                    let back = matches!(quick.remote, Remote::Failed)
                        && (quick.selection.machine.as_ref())
                            .is_some_and(|id| machine_places::of_machine(id).connected);
                    if back {
                        quick.read_place(window, cx);
                    }
                    cx.notify();
                });
                if went.is_err() {
                    return;
                }
            }
        })
    }

    /// Nothing about the destination changes while a launch is on its way.
    pub fn locked(&self) -> bool {
        self.busy
    }

    /// An interrupted launch nobody checked yet blocks another.
    pub fn unfinished(&self) -> bool {
        self.launch.as_ref().is_some_and(|launch| {
            launch.phase != "completed" && self.reviewed.as_deref() != Some(launch.id.as_str())
        })
    }

    /// No project, or nothing to run it on.
    pub fn blocked(&self, cx: &gpui::App) -> bool {
        (self.project().is_none() && !self.selection.without_project)
            || self.composer.read(cx).new_task_pick().is_none()
    }

    fn save_selection(&mut self, cx: &gpui::App) {
        if let Some(path) = &self.selection_path
            && self.selection.save(path).is_err()
        {
            self.error = Some(cx.t("quickComposer.saveFailed").to_string());
        }
    }

    pub fn focus_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer
            .update(cx, |composer, cx| composer.focus(window, cx));
    }

    /// The composer on the place and project picked: whose agents it lists,
    /// where its files are, and the one draft.
    fn point_composer(&mut self, cx: &mut Context<Self>) {
        let machine = self.selection.machine.clone();
        let session = if self.selection.without_project {
            Some(no_project::session())
        } else {
            self.project().map(|project| ComposerSession {
                start: Some(ThreadStart {
                    workspace_id: DRAFT.into(),
                    project_id: project.project_id.clone(),
                    additional_workspace_ids: Vec::new(),
                    name: None,
                    auto_named: true,
                }),
                workspace_path: Some(match &machine {
                    Some(machine) => machine_path(machine, &project.root_path),
                    None => project.root_path.clone(),
                }),
                project_id: Some(project.project_id),
                ..ComposerSession::default()
            })
        };
        let endpoint = machine.and_then(|machine| Some(self.api.as_ref()?.on_machine(&machine)));
        self.composer.update(cx, |composer, cx| {
            composer.set_endpoint(endpoint, cx);
            composer.set_session(session.unwrap_or_default(), cx);
        });
    }

    /// `refresh`: the projects, the machines and the last launch.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_sequence += 1;
        let sequence = self.load_sequence;
        self.loading = true;
        cx.notify();
        let (api, db_path) = (self.api.clone(), self.db_path.clone());
        let untitled = cx.t("sidebar.newWorkspace").to_string();
        cx.spawn_in(window, async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move {
                    let data = crate::data::loader::load(&db_path, &untitled)
                        .map_err(|error| error.to_string())?;
                    let launch = api
                        .as_ref()
                        .and_then(|api| api.quick_composer_raw().ok())
                        .and_then(|status| launch_of(&status));
                    // No answer keeps the machines as they were.
                    let machines = api.as_ref().and_then(|api| api.machines().ok());
                    let screen_only = api.as_ref().and_then(|api| api.screen_only().ok());
                    Ok::<_, String>((data, launch, machines, screen_only))
                })
                .await;
            let _ = this.update_in(cx, |quick, window, cx| {
                if sequence != quick.load_sequence {
                    return;
                }
                quick.loading = false;
                match read {
                    Ok((data, launch, machines, screen_only)) => {
                        quick.projects = data.projects;
                        quick.linked = data.linked_folders;
                        if let Some(screen_only) = screen_only {
                            quick.screen_only = screen_only;
                        }
                        if let Some(machines) = machines {
                            quick.machines = machines;
                            quick.settle_place();
                        }
                        if !quick.busy {
                            quick.launch = launch;
                        }
                        // Keep a saved choice even when it is gone; never send
                        // somewhere else silently.
                        if quick.selection.project_id.is_empty() {
                            if let Some(first) = quick.projects.first() {
                                quick.selection.project_id = first.project_id.clone();
                                if std::mem::take(&mut quick.only_conversation) {
                                    quick.selection.without_project = false;
                                }
                                quick.save_selection(cx);
                            } else if quick.selection.machine.is_none()
                                && !quick.selection.without_project
                            {
                                quick.selection.without_project = true;
                                quick.only_conversation = true;
                            }
                        }
                        quick.error = None;
                    }
                    Err(error) => quick.error = Some(error),
                }
                quick.read_place(window, cx);
                quick.point_composer(cx);
                quick.fetch_base(cx);
                quick.keep_prompt(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// An interrupted launch's prompt is in the field, even when its draft
    /// is not.
    fn keep_prompt(&mut self, cx: &mut Context<Self>) {
        if self.busy || !self.unfinished() {
            return;
        }
        let Some(launch) = &self.launch else {
            return;
        };
        let prompt = launch.request.turn.raw_prompt.clone();
        self.composer.update(cx, |composer, cx| {
            if composer.prompt(cx).trim().is_empty() {
                composer.set_quick_prompt(&prompt, cx);
            }
        });
    }

    fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy = busy;
        self.composer
            .update(cx, |composer, cx| composer.set_quick_busy(busy, cx));
        cx.notify();
    }

    /// `project`: none for a conversation.
    fn request(&self, project: Option<Project>, turn: QuickTurn) -> Request {
        let options = turn.options;
        let (project_id, name, root_path, base_branch) = project
            .map(|project| {
                (
                    project.project_id,
                    project.name,
                    project.root_path,
                    project.base_branch,
                )
            })
            .unwrap_or_default();
        Request {
            without_project: self.selection.without_project,
            machine: self.selection.machine.clone(),
            clone_url: self
                .selection
                .picked()
                .and_then(|picked| picked.clone_url.clone()),
            project_id,
            name,
            root_path,
            base_branch,
            isolation_mode: self.selection.mode().to_string(),
            include_linked_folders: self.selection.includes_linked(),
            provider_runtime: if cfg!(test) {
                None
            } else {
                crate::data::provider_runtime::for_provider(&turn.provider_id)
            },
            provider_id: turn.provider_id,
            model_id: turn.model_id,
            turn: Turn {
                raw_prompt: turn.prompt,
                envelope: Envelope {
                    effort: options.effort,
                    approval_policy: options.approval_policy,
                    plan_mode: options.plan_mode,
                    fast_mode: options.fast_mode,
                    tool_instructions: options.tool_instructions,
                },
            },
        }
    }

    /// `submit`: the launch, step by step, off the UI thread.
    fn submit(&mut self, turn: QuickTurn, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.unfinished() || self.blocked(cx) || self.away() {
            return;
        }
        // `blocked` left only "Sem projeto" with none.
        let (Some(api), project) = (self.api.clone(), self.project()) else {
            return;
        };
        let shown = match &project {
            Some(project) => project.display_name.clone(),
            None => cx.t("noProject.label").to_string(),
        };
        let request = self.request(project, turn);
        self.error = None;
        self.set_busy(true, cx);
        let steps = DesktopSteps {
            api,
            db_path: self.db_path.clone(),
        };
        let (progress, mut seen) = futures::channel::mpsc::unbounded::<Launch>();
        cx.spawn_in(window, async move |this, cx| {
            use futures::StreamExt;
            let work = cx.background_executor().spawn(async move {
                let mut report = |launch: &Launch| {
                    let _ = progress.unbounded_send(launch.clone());
                };
                execute(Launch::new(request), &steps, &mut report)
            });
            // Each saved step shows as it happens.
            let follow = async {
                while let Some(launch) = seen.next().await {
                    let _ = this.update(cx, |quick, cx| {
                        quick.launch = Some(launch);
                        cx.notify();
                    });
                }
            };
            let (done, ()) = futures::join!(work, follow);
            let _ = this.update_in(cx, |quick, _, cx| {
                quick.set_busy(false, cx);
                let completed = done.phase == "completed";
                let seed = Seed::of(&done, shown);
                quick.launch = Some(done);
                if completed {
                    quick
                        .composer
                        .update(cx, |composer, cx| composer.clear_quick(cx));
                    cx.emit(QuickComposerEvent::Launched(Box::new(seed)));
                }
            });
        })
        .detach();
    }

    /// "Já conferi": the interrupted launch no longer holds the next one.
    pub fn recover(&mut self, cx: &mut Context<Self>) {
        let Some(launch) = self.launch.clone() else {
            return;
        };
        if self.busy {
            return;
        }
        if launch.phase == "failed" {
            self.reviewed = Some(launch.id);
            cx.notify();
            return;
        }
        let Some(api) = self.api.clone() else {
            return;
        };
        let next = Launch {
            revision: launch.revision + 1,
            phase: "failed".into(),
            error: Some(cx.t("quickComposer.interrupted").to_string()),
            ..launch
        };
        cx.spawn(async move |this, cx| {
            let steps = DesktopSteps {
                api,
                db_path: PathBuf::new(),
            };
            let saved = cx
                .background_executor()
                .spawn(async move { steps.checkpoint(&next) })
                .await;
            let _ = this.update(cx, |quick, cx| {
                match saved {
                    Ok(saved) => {
                        quick.reviewed = Some(saved.id.clone());
                        quick.launch = Some(saved);
                    }
                    Err(error) => quick.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_task(&mut self, cx: &mut Context<Self>) {
        let launch = self.launch.as_ref();
        cx.emit(QuickComposerEvent::OpenTask {
            workspace_id: launch.and_then(|launch| launch.workspace_id.clone()),
            session_id: launch.and_then(|launch| launch.session_id.clone()),
        });
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        cx.emit(QuickComposerEvent::Close);
    }

    /// Esc: what is open first, the window last (the draft stays).
    pub fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let composer = self
            .composer
            .update(cx, |composer, cx| composer.escape(window, cx));
        if composer {
            self.focus_text(window, cx);
        } else if self.chooser.is_some() {
            self.close_chooser(window, cx);
        } else {
            self.close(cx);
        }
    }
}
