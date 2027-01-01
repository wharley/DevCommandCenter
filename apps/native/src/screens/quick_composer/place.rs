//! Where the task goes, with "Nova tarefa"'s own choices: this computer or
//! a paired machine, the project there (one only on this Mac is cloned by
//! the machine when the prompt is sent), worktree or the checkout itself,
//! and the project's linked folders.

use gpui::{Context, Window};

use super::{Destination, QuickComposer, Remote};
use crate::data::machine_clone::Clonable;
use crate::data::machine_places;
use crate::data::quick_selection::Picked;
use crate::data::tasks::Project;
use crate::i18n::Translate;
use crate::screens::new_task::refusal;

impl QuickComposer {
    /// None for "Sem projeto" too.
    pub fn project(&self) -> Option<Project> {
        if self.selection.without_project {
            return None;
        }
        if self.selection.machine.is_some() {
            return self.selection.picked().map(Picked::project);
        }
        self.projects
            .iter()
            .find(|project| project.project_id == self.selection.project_id && !project.missing)
            .cloned()
    }

    /// The projects a task can start in where it is going.
    pub fn here(&self) -> &[Project] {
        match (&self.selection.machine, &self.remote) {
            (None, _) => &self.projects,
            (Some(_), Remote::Read(place)) => &place.projects,
            (Some(_), _) => &[],
        }
    }

    /// This Mac's projects the machine would clone.
    pub fn clonable(&self) -> &[Clonable] {
        match (&self.selection.machine, &self.remote) {
            (Some(_), Remote::Read(place)) => &place.clonable,
            _ => &[],
        }
    }

    pub fn place_name(&self, cx: &gpui::App) -> String {
        match &self.selection.machine {
            None => cx.t("newTask.where.here").to_string(),
            Some(id) => self
                .machines
                .iter()
                .find(|machine| &machine.id == id)
                .map(|machine| machine.name.trim().to_string())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| machine_places::of_machine(id).name),
        }
    }

    /// The machine picked does not answer.
    pub fn away(&self) -> bool {
        self.selection.machine.as_ref().is_some_and(|id| {
            matches!(self.remote, Remote::Failed) || !machine_places::of_machine(id).connected
        })
    }

    pub fn linked_count(&self) -> usize {
        if self.selection.machine.is_some() {
            return 0;
        }
        self.project()
            .and_then(|project| self.linked.get(&project.id))
            .map_or(0, |linked| linked.paths.len())
    }

    /// The other computers changed what the choice may be: a machine
    /// removed is no place any more, and a Mac that is only a screen starts
    /// nothing itself.
    pub(super) fn settle_place(&mut self) {
        let known = |id: &String| self.machines.iter().any(|machine| &machine.id == id);
        if self.selection.machine.as_ref().is_some_and(|id| !known(id)) {
            self.selection.machine = None;
        }
        if self.screen_only.on && self.selection.machine.is_none() {
            self.selection.machine = self
                .screen_only
                .machine
                .clone()
                .filter(known)
                .or_else(|| self.machines.first().map(|machine| machine.id.clone()));
        }
    }

    pub fn set_place(
        &mut self,
        machine: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selection.machine == machine
            || self.locked()
            || (machine.is_none() && self.screen_only.on)
        {
            return;
        }
        // The machine chosen last is where the next task goes.
        if self.screen_only.on
            && let Some(api) = self.api.clone()
        {
            self.screen_only.machine = machine.clone();
            let saved = self.screen_only.clone();
            cx.background_executor()
                .spawn(async move {
                    let _ = api.set_screen_only(&saved);
                })
                .detach();
        }
        self.selection.machine = machine;
        self.refused = None;
        self.leave_not_started();
        self.save_selection(cx);
        self.read_place(window, cx);
        self.point_composer(cx);
        let first = self.first_row();
        if let Some(chooser) = &mut self.chooser {
            chooser.highlighted = first;
        }
        cx.notify();
    }

    /// The machine's projects, and what it could clone.
    pub(super) fn read_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.remote = Remote::Reading;
        let (Some(machine), Some(api)) = (self.selection.machine.clone(), self.api.clone()) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let asked = machine.clone();
            let read = cx
                .background_executor()
                .spawn(async move { api.machine_place(&asked) })
                .await;
            let _ = this.update_in(cx, |quick, _, cx| {
                // Another place was picked while this one was read.
                if quick.selection.machine.as_deref() != Some(machine.as_str()) {
                    return;
                }
                quick.remote = match read {
                    Ok(place) => Remote::Read(place),
                    Err(_) => Remote::Failed,
                };
                if matches!(quick.remote, Remote::Read(_)) {
                    quick.settle_project(&machine, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The machine's list is here: the project kept follows it (one cloned
    /// meanwhile is there now, a renamed one shows its name), and the first
    /// one stands when nothing was ever picked there.
    fn settle_project(&mut self, machine: &str, cx: &mut Context<Self>) {
        let kept = self.selection.on_machines.get(machine).cloned();
        let there = |project: &&Project| {
            kept.as_ref()
                .is_some_and(|kept| kept.project_id == project.project_id)
        };
        let next = match self.here().iter().find(there) {
            Some(project) => Some(Picked::of(project)),
            None => match &kept {
                // Still only on this Mac.
                Some(kept)
                    if self
                        .clonable()
                        .iter()
                        .any(|row| Some(&row.url) == kept.clone_url.as_ref()) =>
                {
                    return;
                }
                // Gone from the machine: never another one in silence.
                Some(_) => None,
                None => self.here().first().map(Picked::of),
            },
        };
        if next == kept {
            return self.fetch_base(cx);
        }
        match next {
            Some(picked) => {
                self.selection
                    .on_machines
                    .insert(machine.to_string(), picked);
            }
            None => {
                self.selection.on_machines.remove(machine);
            }
        }
        self.save_selection(cx);
        self.point_composer(cx);
        self.fetch_base(cx);
    }

    pub fn pick_project(&mut self, project: &Project, window: &mut Window, cx: &mut Context<Self>) {
        if project.missing || self.locked() {
            return;
        }
        match self.selection.machine.clone() {
            Some(machine) => {
                self.selection
                    .on_machines
                    .insert(machine, Picked::of(project));
            }
            None => self.selection.project_id = project.project_id.clone(),
        }
        self.selection.without_project = false;
        self.picked(window, cx);
    }

    pub(super) fn picked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refused = None;
        self.leave_not_started();
        self.save_selection(cx);
        self.point_composer(cx);
        self.fetch_base(cx);
        self.close_chooser(window, cx);
    }

    /// "Clonar na {máquina}": the machine says whether it can; the clone
    /// itself comes with the task, when the prompt is sent.
    pub fn pick_to_clone(&mut self, row: &Clonable, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(machine), Some(api)) = (self.selection.machine.clone(), self.api.clone()) else {
            return;
        };
        if self.locked() || self.asking.is_some() {
            return;
        }
        self.asking = Some(row.url.clone());
        self.refused = None;
        cx.notify();
        let row = row.clone();
        cx.spawn_in(window, async move |this, cx| {
            let (asked, url) = (machine.clone(), row.url.clone());
            let who = cx
                .background_executor()
                .spawn(async move { api.who_clones(&asked, &url).ok() })
                .await;
            let _ = this.update_in(cx, |quick, window, cx| {
                quick.asking = None;
                if quick.selection.machine.as_deref() != Some(machine.as_str()) {
                    return cx.notify();
                }
                match who {
                    Some(who) if !who.clones => {
                        let (title, rest) = refusal(&who, &quick.place_name(cx));
                        quick.refused = Some(format!("{title} {rest}"));
                        cx.notify();
                    }
                    // An older machine does not say: its clone will.
                    _ => {
                        quick
                            .selection
                            .on_machines
                            .insert(machine, Picked::to_clone(&row));
                        quick.selection.without_project = false;
                        quick.picked(window, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub fn set_mode(&mut self, local: bool, cx: &mut Context<Self>) {
        if self.locked() || self.selection.clones() {
            return;
        }
        self.selection.set_mode(local);
        self.save_selection(cx);
        cx.notify();
    }

    pub fn set_linked(&mut self, include: bool, cx: &mut Context<Self>) {
        if self.locked() {
            return;
        }
        self.selection.set_linked(include);
        self.save_selection(cx);
        cx.notify();
    }

    /// The project's base is brought from its remote while the person
    /// writes, by the computer that has it; the task never waits for it.
    pub(super) fn fetch_base(&self, cx: &mut Context<Self>) {
        if self.selection.clones() || cfg!(test) {
            return;
        }
        let Some(Destination { project, api }) = self.destination() else {
            return;
        };
        cx.background_executor()
            .spawn(async move {
                let _ = api.fetch_base(&project.root_path, &project.base_branch);
            })
            .detach();
    }

    /// The project picked and the computer it is on.
    pub(super) fn destination(&self) -> Option<Destination> {
        let api = self.api.clone()?;
        Some(Destination {
            project: self.project()?,
            api: match &self.selection.machine {
                Some(machine) => api.on_machine(machine),
                None => api,
            },
        })
    }
}
