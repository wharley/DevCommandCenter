//! Whose skills the page shows: the project and, in it, the task whose
//! folder a change is written to. It starts on the open task and stays
//! where the person puts it; nothing moves while something is being written.

use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};

use super::{Skills, SkillsEvent};
use crate::data::skill_places::{SkillPlaces, SkillTask};
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, Menu, MenuAlign, MenuEntry, MenuItem};

/// The tasks a menu lists, newest first: it does not scroll.
const TASKS: usize = 14;

type Choice = (
    SharedString,
    bool,
    Box<dyn Fn(&mut Skills, &mut Context<Skills>)>,
);

impl Skills {
    /// The app's projects and tasks, as they change.
    pub fn set_places(&mut self, places: SkillPlaces, cx: &mut Context<Self>) {
        if self.places == places {
            return;
        }
        self.places = places;
        if self.can_move() && self.started_on.is_some() {
            let gone = match &self.task {
                Some(id) => !self.places.tasks.iter().any(|task| &task.id == id),
                // A project with no task got its first.
                None => match &self.project {
                    Some(root) => self.places.of_project(root).next().is_some(),
                    None => true,
                },
            };
            if gone {
                self.go_to_project(self.project.clone(), cx);
            }
        }
        cx.notify();
    }

    /// The page came on screen with `open` as the open task. Another task
    /// than last time moves the page to it; the same one leaves it as it was.
    pub fn enter(&mut self, open: Option<String>, cx: &mut Context<Self>) {
        if !self.can_move() {
            return;
        }
        if self.started_on.as_ref() != Some(&open) {
            let task = self
                .places
                .tasks
                .iter()
                .find(|task| Some(&task.task) == open.as_ref() || Some(&task.id) == open.as_ref())
                .cloned();
            self.started_on = Some(open);
            match task {
                Some(task) => self.go_to_task(task, cx),
                None => self.go_to_project(self.project.clone(), cx),
            }
        } else {
            self.refresh(cx);
        }
    }

    /// Nothing is being written: the page may change folders.
    pub(super) fn can_move(&self) -> bool {
        self.form.is_none() && self.rule_form.is_none() && self.testing_form.is_none() && !self.busy
    }

    fn go_to_task(&mut self, task: SkillTask, cx: &mut Context<Self>) {
        self.project = Some(task.project);
        self.go(Some(task.checkout), Some(task.id), cx);
    }

    /// The project's newest task, or its own folder, only to read.
    fn go_to_project(&mut self, root: Option<String>, cx: &mut Context<Self>) {
        let known = |root: &String| {
            let projects = &self.places.projects;
            projects.iter().any(|project| &project.root == root)
        };
        let root = root
            .filter(known)
            .or_else(|| Some(self.places.projects.first()?.root.clone()));
        let task = root
            .as_deref()
            .and_then(|root| self.places.of_project(root).next().cloned());
        match task {
            Some(task) => self.go_to_task(task, cx),
            None => {
                self.project = root.clone();
                self.go(root, None, cx);
            }
        }
    }

    fn go(&mut self, root: Option<String>, task: Option<String>, cx: &mut Context<Self>) {
        if self.root != root {
            self.skills.clear();
            self.rules.clear();
            self.testing = Default::default();
            self.detections.clear();
            self.picked = None;
        }
        self.root = root;
        self.task = task;
        self.refresh(cx);
        cx.notify();
    }

    pub(super) fn task_place(&self) -> Option<&SkillTask> {
        let id = self.task.as_ref()?;
        self.places.tasks.iter().find(|task| &task.id == id)
    }

    /// "Grava em “…”", for the forms' foot.
    pub(super) fn saves_in(&self, cx: &Context<Self>) -> Option<SharedString> {
        let task = task_label(self.task_place()?);
        Some(cx.t_with("skills.savesIn", &Args::default().with("task", task)))
    }

    fn selector(
        &self,
        id: &'static str,
        icon: &'static str,
        label: SharedString,
        heading: SharedString,
        choices: Vec<Choice>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let locked = !self.can_move();
        let face = move || {
            div()
                .debug_selector(move || id.into())
                .flex()
                .items_center()
                .gap(px(6.0))
                .h(px(28.0))
                .max_w(px(230.0))
                .px(px(9.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(colors.border)
                .bg(colors.popover)
                .text_size(px(12.0))
                .child(Icon::new(icon).size(13.0).color(colors.muted_foreground))
                .child(div().min_w_0().truncate().child(label.clone()))
                .child(Icon::new("chevron-down").size(12.0))
        };
        if locked {
            return face().opacity(0.5).into_any_element();
        }
        let this = cx.entity().downgrade();
        let choices = std::rc::Rc::new(choices);
        Menu::dropdown(
            id,
            move |_| face().cursor_pointer().into_any_element(),
            move |_, _| {
                let items = (0..choices.len()).map(|index| {
                    let (label, chosen, _) = &choices[index];
                    let (this, all) = (this.clone(), choices.clone());
                    let item = MenuItem::new(label.clone(), move |_, cx| {
                        let _ = this.update(cx, |skills, cx| (all[index].2)(skills, cx));
                    });
                    MenuEntry::Item(if *chosen { item.trailing("✓") } else { item })
                });
                std::iter::once(MenuEntry::Label(heading.clone()))
                    .chain(items)
                    .collect()
            },
        )
        .align(MenuAlign::End)
        .into_any_element()
    }

    /// The project and the task, at the title's right.
    pub(super) fn selectors(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let root = self.project.clone()?;
        let project = self
            .places
            .projects
            .iter()
            .find(|project| project.root == root)?;
        let projects = self
            .places
            .projects
            .iter()
            .map(|project| {
                let to = project.root.clone();
                let go = move |skills: &mut Skills, cx: &mut Context<Skills>| {
                    skills.go_to_project(Some(to.clone()), cx)
                };
                (
                    SharedString::from(project.name.clone()),
                    project.root == root,
                    Box::new(go) as _,
                )
            })
            .collect();
        let project = self.selector(
            "skills-project",
            "folder",
            project.name.clone().into(),
            cx.t("skills.place.project"),
            projects,
            cx,
        );
        let task = self.task_place().map(|current| {
            let mut listed: Vec<&SkillTask> = self.places.of_project(&root).take(TASKS).collect();
            if !listed.iter().any(|task| task.id == current.id) {
                listed.push(current);
            }
            let tasks = listed
                .into_iter()
                .map(|task| {
                    let to = task.clone();
                    let go = move |skills: &mut Skills, cx: &mut Context<Skills>| {
                        skills.go_to_task(to.clone(), cx)
                    };
                    (
                        SharedString::from(task_label(task)),
                        task.id == current.id,
                        Box::new(go) as _,
                    )
                })
                .collect();
            self.selector(
                "skills-task",
                "git-branch",
                task_label(current).into(),
                cx.t("skills.place.task"),
                tasks,
                cx,
            )
        });
        Some(
            div()
                .flex()
                .min_w_0()
                .gap(px(8.0))
                .child(project)
                .children(task)
                .into_any_element(),
        )
    }

    /// Why nothing can be written, and the way to.
    pub(super) fn read_only_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let root = self.project.clone().filter(|_| self.task.is_none())?;
        let colors = cx.theme().colors.clone();
        Some(
            div()
                .debug_selector(|| "skills-read-only".into())
                .flex()
                .flex_none()
                .items_center()
                .gap(px(10.0))
                .px(px(28.0))
                .py(px(8.0))
                .border_b_1()
                .border_color(crate::ui::surface_edge(cx.theme()))
                .bg(colors.muted.opacity(0.4))
                .text_size(px(12.5))
                .child(
                    Icon::new("lightbulb")
                        .size(15.0)
                        .color(colors.muted_foreground),
                )
                .child(div().min_w_0().child(cx.t("skills.readOnly")))
                .child(
                    Button::new("skills-new-task")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(SkillsEvent::NewTask(root.clone()))
                        }))
                        .child(Icon::new("plus").size(13.0))
                        .child(cx.t("skills.place.newTask")),
                )
                .into_any_element(),
        )
    }
}

fn task_label(task: &SkillTask) -> String {
    match &task.machine {
        Some(machine) => format!("{} · {machine}", task.name),
        None => task.name.clone(),
    }
}
