//! Choosing where and in which project, inside the window: the search with
//! the computers beside it, each one's projects, and how the task runs
//! there. ⌘P opens it, ⇥ changes the computer, ↑↓ and ⏎ pick.

use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, KeyDownEvent, ScrollHandle, SharedString,
    Subscription, Window, div, prelude::*, px,
};

use super::{QuickComposer, Remote, no_project};
use crate::data::machine_clone::Clonable;
use crate::data::quick_composer::LOCAL;
use crate::data::tasks::Project;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::theme::color::oklch;
use crate::ui::{
    Button, ButtonSize, ButtonVariant, Checkbox, Icon, TextInput, TextInputEvent, spinner,
};

const ROW: f32 = 44.0;
/// Six rows and a bit of the next: there is more below.
const LIST: f32 = ROW * 6.4;

pub struct Chooser {
    pub search: Entity<TextInput>,
    pub highlighted: usize,
    scroll: ScrollHandle,
    _events: Subscription,
}

#[derive(Clone)]
pub enum Row {
    /// "Sem projeto", the first choice on every computer.
    WithoutProject,
    Project(Project),
    Clone(Clonable),
}

impl QuickComposer {
    pub fn toggle_chooser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chooser.is_some() {
            self.close_chooser(window, cx);
        } else {
            self.open_chooser(window, cx);
        }
    }

    pub fn open_chooser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() || self.chooser.is_some() {
            return;
        }
        let placeholder = cx.t("quickComposer.search");
        let search = cx.new(|cx| TextInput::new(window, cx).with_placeholder(placeholder));
        let events = cx.subscribe_in(&search, window, |quick, _, event, window, cx| match event {
            TextInputEvent::Changed => {
                if let Some(chooser) = &mut quick.chooser {
                    chooser.highlighted = 0;
                    chooser.scroll.scroll_to_item(0);
                }
                cx.notify();
            }
            TextInputEvent::Submitted => quick.pick_highlighted(window, cx),
            TextInputEvent::Cancelled | TextInputEvent::Blurred => {}
        });
        search.update(cx, |search, cx| search.focus_and_select_all(window, cx));
        self.chooser = Some(Chooser {
            search,
            highlighted: 0,
            scroll: ScrollHandle::new(),
            _events: events,
        });
        // It opens on the project already picked.
        let current = self.project().map(|project| project.project_id);
        let at = self.rows(cx).iter().position(
            |row| matches!(row, Row::Project(project) if Some(&project.project_id) == current.as_ref()),
        );
        self.highlight(at.unwrap_or_else(|| self.first_row()));
        cx.notify();
    }

    pub fn close_chooser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chooser.take().is_some() {
            self.focus_text(window, cx);
        }
        cx.notify();
    }

    fn highlight(&mut self, index: usize) {
        if let Some(chooser) = &mut self.chooser {
            chooser.highlighted = index;
            chooser.scroll.scroll_to_item(index);
        }
    }

    /// "Sem projeto", the place's projects, then the ones it would clone,
    /// as searched.
    pub fn rows(&self, cx: &gpui::App) -> Vec<Row> {
        let query = self
            .chooser
            .as_ref()
            .map(|chooser| chooser.search.read(cx).text().trim().to_lowercase())
            .unwrap_or_default();
        let found = |project: &Project| {
            query.is_empty()
                || project.display_name.to_lowercase().contains(&query)
                || project.name.to_lowercase().contains(&query)
        };
        let without = query.is_empty()
            || cx
                .t("noProject.label")
                .to_lowercase()
                .contains(query.as_str());
        let here = self.here().iter().filter(|project| found(project));
        let clonable = self.clonable().iter().filter(|row| found(&row.project));
        without
            .then_some(Row::WithoutProject)
            .into_iter()
            .chain(here.cloned().map(Row::Project))
            .chain(clonable.cloned().map(Row::Clone))
            .collect()
    }

    fn pick_highlighted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self
            .chooser
            .as_ref()
            .map_or(0, |chooser| chooser.highlighted);
        if let Some(row) = self.rows(cx).get(index).cloned() {
            self.pick_row(&row, window, cx);
        }
    }

    fn pick_row(&mut self, row: &Row, window: &mut Window, cx: &mut Context<Self>) {
        match row {
            Row::WithoutProject => self.pick_without_project(window, cx),
            Row::Project(project) => self.pick_project(project, window, cx),
            Row::Clone(row) => self.pick_to_clone(row, window, cx),
        }
    }

    fn chooser_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.rows(cx).len().saturating_sub(1);
        let at = self
            .chooser
            .as_ref()
            .map_or(0, |chooser| chooser.highlighted);
        match event.keystroke.key.as_str() {
            "down" => self.highlight((at + 1).min(last)),
            "up" => self.highlight(at.saturating_sub(1)),
            "tab" => {
                let places = self.places();
                let current = places
                    .iter()
                    .position(|place| *place == self.selection.machine)
                    .unwrap_or(0);
                let step = if event.keystroke.modifiers.shift {
                    places.len().saturating_sub(1)
                } else {
                    1
                };
                if let Some(next) = places.get((current + step) % places.len().max(1)) {
                    self.set_place(next.clone(), window, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// The computers a task can go to, this one first.
    fn places(&self) -> Vec<Option<String>> {
        let here = (!self.screen_only.on).then_some(None);
        here.into_iter()
            .chain(self.machines.iter().map(|machine| Some(machine.id.clone())))
            .collect()
    }

    fn computers(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.machines.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let colors = theme.colors.clone();
        let raised = if theme.appearance == crate::theme::Appearance::Dark {
            oklch(0.38, 0.0, 0.0)
        } else {
            colors.background
        };
        let here = cx.t(if self.screen_only.on {
            "quickComposer.screenOnly"
        } else {
            "newTask.where.here"
        });
        let places =
            std::iter::once((None, "laptop", here)).chain(self.machines.iter().map(|machine| {
                (
                    Some(machine.id.clone()),
                    "server",
                    SharedString::from(machine.name.trim().to_string()),
                )
            }));
        let segments: Vec<AnyElement> = places
            .enumerate()
            .map(|(index, (place, icon, name))| {
                let on = place == self.selection.machine;
                let off = place.is_none() && self.screen_only.on;
                div()
                    .id(("quick-place", index))
                    .debug_selector(move || format!("quick-place-{index}"))
                    .flex()
                    .flex_shrink_0()
                    .max_w(px(190.0))
                    .items_center()
                    .gap(px(6.0))
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(8.0))
                    .text_size(px(12.0))
                    .line_height(px(17.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.muted_foreground)
                    .when(on, |segment| {
                        segment
                            .bg(raised)
                            .text_color(colors.foreground)
                            .shadow(vec![gpui::BoxShadow {
                                color: gpui::black().opacity(0.14),
                                offset: gpui::point(px(0.0), px(1.0)),
                                blur_radius: px(2.0),
                                spread_radius: px(0.0),
                                inset: false,
                            }])
                    })
                    .when(off, |segment| segment.opacity(0.5))
                    .when(!on && !off, |segment| {
                        segment.cursor_pointer().on_click(cx.listener(
                            move |quick, _, window, cx| quick.set_place(place.clone(), window, cx),
                        ))
                    })
                    .child(Icon::new(icon).size(14.0).stroke(1.8))
                    .child(div().min_w_0().truncate().child(name))
                    .into_any_element()
            })
            .collect();
        Some(
            div()
                .id("quick-places")
                .flex()
                .flex_shrink_0()
                .max_w(px(400.0))
                .overflow_x_scroll()
                .gap(px(2.0))
                .rounded(px(10.0))
                .bg(colors.muted)
                .p(px(3.0))
                .children(segments)
                .into_any_element(),
        )
    }

    fn row(&self, index: usize, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let (project, detail, missing) = match row {
            Row::WithoutProject => (None, cx.t("newTask.conversation.description"), false),
            Row::Project(project) if project.missing => {
                (Some(project), cx.t("newTask.missingFolder"), true)
            }
            Row::Project(project) => (Some(project), project.base_branch.clone().into(), false),
            Row::Clone(row) => (Some(&row.project), cx.t("quickComposer.onlyHere"), false),
        };
        let picked = match project {
            None => self.selection.without_project,
            Some(project) => self.project().is_some_and(|current| {
                current.project_id == project.project_id
                    && matches!(row, Row::Clone(_)) == self.selection.clones()
            }),
        };
        let (face, name) = no_project::face(project, 28.0, 7.0, cx);
        let highlighted = self
            .chooser
            .as_ref()
            .is_some_and(|chooser| chooser.highlighted == index);
        let end: Option<AnyElement> = match row {
            Row::Project(project) => {
                let linked = if self.selection.machine.is_none() {
                    self.linked
                        .get(&project.id)
                        .map_or(0, |linked| linked.paths.len())
                } else {
                    0
                };
                (linked > 0).then(|| {
                    div()
                        .flex_shrink_0()
                        .text_size(px(13.0))
                        .text_color(colors.muted_foreground)
                        .child(cx.t_with("quickComposer.linkedCount", &Args::count(linked as i64)))
                        .into_any_element()
                })
            }
            Row::Clone(clonable) if self.asking.as_ref() == Some(&clonable.url) => {
                Some(spinner("quick-asking", 14.0).into_any_element())
            }
            Row::Clone(clonable) if !picked => {
                let clonable = clonable.clone();
                let args = Args::default().with("name", self.place_name(cx));
                Some(
                    Button::new(("quick-clone", index))
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .text_size(12.5)
                        .on_click(cx.listener(move |quick, _, window, cx| {
                            cx.stop_propagation();
                            quick.pick_to_clone(&clonable, window, cx)
                        }))
                        .child(cx.t_with("quickComposer.cloneOn", &args))
                        .into_any_element(),
                )
            }
            Row::Clone(_) | Row::WithoutProject => None,
        };
        let chosen = row.clone();
        div()
            .id(("quick-row", index))
            .debug_selector(move || format!("quick-row-{index}"))
            .flex()
            .h(px(ROW))
            .flex_shrink_0()
            .items_center()
            .gap(px(10.0))
            .px(px(10.0))
            .rounded(px(10.0))
            .when(highlighted, |row| row.bg(colors.muted))
            .when(missing, |row| row.opacity(0.5))
            .when(!missing, |row| {
                row.cursor_pointer().on_click(
                    cx.listener(move |quick, _, window, cx| quick.pick_row(&chosen, window, cx)),
                )
            })
            .on_mouse_move(cx.listener(move |quick, _, _, cx| {
                if let Some(chooser) = &mut quick.chooser
                    && chooser.highlighted != index
                {
                    chooser.highlighted = index;
                    cx.notify();
                }
            }))
            .child(face)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.0))
                            .line_height(px(17.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(name),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.0))
                            .line_height(px(16.0))
                            .text_color(colors.muted_foreground)
                            .child(detail),
                    ),
            )
            .children(end)
            .when(picked, |row| row.child(Icon::new("check").size(16.0)))
            .into_any_element()
    }

    /// One of the two choices at the foot, its whole half clickable.
    fn option(
        &self,
        id: &'static str,
        checked: bool,
        title: SharedString,
        detail: SharedString,
        toggle: impl Fn(&mut Self, bool, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let muted = cx.theme().colors.muted_foreground;
        div()
            .id(id)
            .debug_selector(move || id.into())
            .flex()
            .flex_1()
            .min_w_0()
            .gap(px(10.0))
            .px(px(18.0))
            .py(px(11.0))
            .cursor_pointer()
            .on_click(cx.listener(move |quick, _, _, cx| toggle(quick, !checked, cx)))
            .child(
                div().mt(px(2.0)).child(
                    Checkbox::new(SharedString::from(format!("{id}-box")), checked).side(15.0),
                ),
            )
            .child(
                div()
                    .min_w_0()
                    .text_size(px(13.0))
                    .line_height(px(18.0))
                    .child(div().font_weight(FontWeight::MEDIUM).child(title))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.0))
                            .text_color(muted)
                            .child(detail),
                    ),
            )
    }

    fn options(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.project()?;
        let border = cx.theme().colors.border;
        let clones = self.selection.clones();
        let worktree = self
            .option(
                "quick-worktree",
                self.selection.mode() != LOCAL,
                cx.t("newTask.execution.worktree"),
                cx.t(if clones {
                    "quickComposer.cloneWorktree"
                } else {
                    "newTask.execution.protectedDescription"
                }),
                |quick, on, cx| quick.set_mode(!on, cx),
                cx,
            )
            .when(clones, |option| option.opacity(0.6));
        let linked = self.linked_count();
        let folders = (linked > 0).then(|| {
            self.option(
                "quick-linked",
                self.selection.includes_linked(),
                cx.t("newTask.linkedFolders"),
                cx.t_with("quickComposer.linkedDetail", &Args::count(linked as i64)),
                |quick, on, cx| quick.set_linked(on, cx),
                cx,
            )
            .border_l_1()
            .border_color(border)
        });
        Some(
            div()
                .flex()
                .border_t_1()
                .border_color(border)
                .child(worktree)
                .children(folders)
                .into_any_element(),
        )
    }

    pub(super) fn chooser_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let chooser = self.chooser.as_ref()?;
        let colors = cx.theme().colors.clone();
        let rows = self.rows(cx);
        let reading = self.selection.machine.is_some() && matches!(self.remote, Remote::Reading)
            || self.loading && self.here().is_empty();
        // "Sem projeto" alone still says what the computer has.
        let none = rows.iter().all(|row| matches!(row, Row::WithoutProject));
        let empty = none.then(|| {
            div()
                .flex()
                .h(px(ROW))
                .items_center()
                .gap(px(8.0))
                .px(px(10.0))
                .text_size(px(13.0))
                .text_color(colors.muted_foreground)
                .when(reading, |line| {
                    line.child(spinner("quick-reading", 13.0))
                        .child(cx.t("quickComposer.loading"))
                })
                .when(!reading, |line| line.child(cx.t("quickComposer.noneFound")))
        });
        Some(
            div()
                .debug_selector(|| "quick-chooser".into())
                .on_key_down(cx.listener(Self::chooser_key))
                .mt(px(10.0))
                .border_t_1()
                .border_color(colors.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .px(px(18.0))
                        .py(px(11.0))
                        .border_b_1()
                        .border_color(colors.border)
                        .text_size(px(14.0))
                        .line_height(px(20.0))
                        .child(
                            Icon::new("search")
                                .size(16.0)
                                .stroke(1.8)
                                .color(colors.muted_foreground),
                        )
                        .child(div().flex_1().min_w_0().child(chooser.search.clone()))
                        .children(self.computers(cx)),
                )
                .child(
                    div()
                        .id("quick-list")
                        .flex()
                        .flex_col()
                        .max_h(px(LIST))
                        .overflow_y_scroll()
                        .track_scroll(&chooser.scroll)
                        .px(px(8.0))
                        .py(px(6.0))
                        .children(
                            rows.iter()
                                .enumerate()
                                .map(|(index, row)| self.row(index, row, cx)),
                        )
                        .children(empty),
                )
                .children(self.options(cx))
                .into_any_element(),
        )
    }
}
