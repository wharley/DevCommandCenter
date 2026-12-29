//! "Anotações" as a page beside the rail (`docs/mockups/anotacoes-e-skills.html`,
//! local): the title and "Nova anotação"; on the left the search,
//! Abertas/Concluídas, the project and conversation filters and the notes;
//! on the right the picked one, written in place (`detail.rs`).

use gpui::{
    AnyElement, Context, Entity, FontWeight, Render, SharedString, Subscription, Window, div,
    prelude::*, px,
};

use super::{NotesWorkspace, StatusFilter, conversations, filtered};
use crate::data::notes::ProjectNote;
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, Menu, MenuEntry, MenuItem, spinner};

/// The list's width, and in a narrow window.
const LIST_WIDTH: f32 = 340.0;
const LIST_NARROW: f32 = 300.0;
const NARROW: f32 = 1000.0;

/// The page's place in the main area; what it shows is the workspace's,
/// which also draws the balloons and dialogs over the window.
pub struct NotesPage {
    workspace: Entity<NotesWorkspace>,
    _changes: Subscription,
}

impl NotesPage {
    pub fn new(workspace: Entity<NotesWorkspace>, cx: &mut Context<Self>) -> Self {
        let changes = cx.observe(&workspace, |_, _, cx| cx.notify());
        Self {
            workspace,
            _changes: changes,
        }
    }
}

impl Render for NotesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.workspace
            .update(cx, |workspace, cx| workspace.page(window, cx))
    }
}

impl NotesWorkspace {
    /// The notes the filters leave, in the list's order.
    pub(super) fn shown(&self, cx: &gpui::App) -> Vec<ProjectNote> {
        filtered(
            &self.store.read(cx).notes,
            self.status,
            self.project_filter.as_deref(),
            self.conversation_filter.as_deref(),
            self.search.read(cx).text(),
        )
        .into_iter()
        .cloned()
        .collect()
    }

    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let shown = self.shown(cx);
        self.follow_selection(&shown, window, cx);
        let colors = cx.theme().colors.clone();
        let edge = crate::ui::surface_edge(cx.theme());
        let store = self.store.read(cx);
        let (loading, failed) = (store.loading, store.error.is_some());
        let detail = match &self.editor {
            Some(editor) if !loading && !failed => editor
                .balloon
                .clone()
                .update(cx, |note, cx| note.detail(window, cx)),
            _ => self.no_detail(loading, failed, cx),
        };
        let width = if f32::from(window.viewport_size().width) < NARROW {
            LIST_NARROW
        } else {
            LIST_WIDTH
        };
        let list = self.list(&shown, cx);
        div()
            .id("notes-page")
            .debug_selector(|| "notes-page".into())
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(colors.background)
            .text_color(colors.foreground)
            .text_size(px(14.0))
            .line_height(gpui::relative(1.45))
            .child(self.page_head(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_none()
                            .w(px(width))
                            .min_h_0()
                            .border_r_1()
                            .border_color(edge)
                            .child(list),
                    )
                    .child(div().flex().flex_1().min_w_0().min_h_0().child(detail)),
            )
            .into_any_element()
    }

    fn page_head(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let edge = crate::ui::surface_edge(cx.theme());
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(18.0))
            .px(px(28.0))
            .pt(px(22.0))
            .pb(px(16.0))
            .border_b_1()
            .border_color(edge)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(20.0))
                            .line_height(px(26.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(cx.t("notes.headingShort")),
                    )
                    .child(
                        div()
                            .mt(px(4.0))
                            .text_size(px(12.5))
                            .line_height(px(19.0))
                            .text_color(colors.muted_foreground)
                            .child(cx.t("notes.description")),
                    ),
            )
            .child(self.new_button("notes-new", true, cx))
            .into_any_element()
    }

    /// "Nova anotação", with its shortcut on the page's head.
    pub(super) fn new_button(
        &self,
        id: &'static str,
        shortcut: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        Button::new(id)
            .size(ButtonSize::Default)
            .disabled(self.creating || self.store.read(cx).loading)
            .on_click(cx.listener(|workspace, _, _, cx| workspace.create(String::new(), cx)))
            .child(Icon::new("plus").size(14.0))
            .child(cx.t("notes.new"))
            .when(shortcut, |button| {
                button.child(div().opacity(0.6).text_size(px(11.0)).child(
                    if cfg!(target_os = "macos") {
                        "⌘⇧N"
                    } else {
                        "Ctrl+Shift+N"
                    },
                ))
            })
            .into_any_element()
    }

    fn status_tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let notes = &self.store.read(cx).notes;
        let counts = [StatusFilter::Open, StatusFilter::Completed].map(|status| {
            let count = notes
                .iter()
                .filter(|note| {
                    note.status == status.key()
                        && self
                            .project_filter
                            .as_deref()
                            .is_none_or(|id| note.project_id == id)
                })
                .count();
            (status, count)
        });
        let tabs = counts.map(|(status, count)| {
            let chosen = self.status == status;
            div()
                .id(SharedString::from(format!("notes-status-{}", status.key())))
                .debug_selector(move || format!("notes-status-{}", status.key()))
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(5.0))
                .py(px(4.0))
                .rounded(px(7.0))
                .text_size(px(12.0))
                .cursor_pointer()
                .map(|tab| {
                    if chosen {
                        tab.bg(colors.popover)
                            .text_color(colors.foreground)
                            .shadow_sm()
                    } else {
                        tab.text_color(colors.muted_foreground)
                    }
                })
                .on_click(cx.listener(move |workspace, _, _, cx| workspace.set_status(status, cx)))
                .child(cx.t(&format!("notes.{}", status.key())))
                .child(
                    div()
                        .text_size(px(10.5))
                        .opacity(0.65)
                        .child(count.to_string()),
                )
        });
        div()
            .flex()
            .gap(px(2.0))
            .p(px(3.0))
            .rounded(px(9.0))
            .bg(colors.muted)
            .children(tabs)
            .into_any_element()
    }

    fn filters(&self, cx: &mut Context<Self>) -> AnyElement {
        let project = self.project_filter.clone();
        let projects = self.all_projects(cx);
        let project_label = project
            .as_ref()
            .and_then(|id| projects.iter().find(|known| &known.id == id))
            .map(|known| known.name.clone())
            .unwrap_or_else(|| cx.t("notes.allProjects").to_string());
        let mut project_choices = vec![(None, cx.t("notes.allProjects").to_string())];
        project_choices.extend(
            projects
                .into_iter()
                .map(|known| (Some(known.id), known.name)),
        );
        let every = cx.t("notes.allConversations").to_string();
        let mut conversation_choices = vec![(None, every.clone())];
        conversation_choices.extend(
            conversations(&self.store.read(cx).notes, project.as_deref())
                .into_iter()
                .map(|title| (Some(title.clone()), title)),
        );
        let conversation_label = self.conversation_filter.clone().unwrap_or(every);
        div()
            .flex()
            .gap(px(8.0))
            .child(div().flex_1().min_w_0().child(self.select(
                "notes-project-filter",
                project_label,
                project_choices,
                Self::set_project_filter,
                cx,
            )))
            .child(div().flex_1().min_w_0().child(self.select(
                "notes-conversation-filter",
                conversation_label,
                conversation_choices,
                Self::set_conversation_filter,
                cx,
            )))
            .into_any_element()
    }

    fn list(&self, shown: &[ProjectNote], cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let edge = crate::ui::surface_edge(cx.theme());
        let rows: Vec<AnyElement> = shown
            .iter()
            .enumerate()
            .map(|(index, note)| self.row(note, index, cx))
            .collect();
        let clear = (self.status == StatusFilter::Completed && !shown.is_empty()).then(|| {
            let ids: Vec<String> = shown.iter().map(|note| note.id.clone()).collect();
            div()
                .flex_none()
                .border_t_1()
                .border_color(edge)
                .px(px(10.0))
                .py(px(8.0))
                .child(
                    Button::new("notes-clear-completed")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .muted()
                        .on_click(cx.listener(move |workspace, _, _, cx| {
                            workspace.ask_delete(ids.clone(), cx)
                        }))
                        .child(Icon::new("trash-2").size(13.0))
                        .child(cx.t("notes.clearCompleted")),
                )
        });
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(px(9.0))
                    .px(px(14.0))
                    .pt(px(14.0))
                    .pb(px(10.0))
                    .child(
                        div()
                            .debug_selector(|| "notes-search".into())
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .h(px(32.0))
                            .px(px(10.0))
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(colors.border)
                            .bg(colors.popover)
                            .text_color(colors.muted_foreground)
                            .child(Icon::new("search").size(14.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.5))
                                    .text_color(colors.foreground)
                                    .child(self.search.clone()),
                            ),
                    )
                    .child(self.status_tabs(cx))
                    .child(self.filters(cx)),
            )
            .child(
                div()
                    .id("notes-list")
                    .debug_selector(|| "notes-list".into())
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(8.0))
                    .pb(px(10.0))
                    .children(rows),
            )
            .children(clear)
            .into_any_element()
    }

    /// The right side with no note on it: reading, the error, or nothing.
    fn no_detail(&self, loading: bool, failed: bool, cx: &mut Context<Self>) -> AnyElement {
        if !loading && !failed {
            return self.empty(cx);
        }
        let colors = cx.theme().colors.clone();
        div()
            .debug_selector(move || {
                if loading {
                    "notes-loading"
                } else {
                    "notes-error"
                }
                .into()
            })
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .p(px(30.0))
            .text_size(px(12.0))
            .text_color(colors.muted_foreground)
            .map(|side| {
                if loading {
                    side.child(spinner("notes-loading", 20.0))
                        .child(cx.t("notes.loading"))
                } else {
                    side.child(cx.t("notes.loadError")).child(
                        Button::new("notes-retry")
                            .size(ButtonSize::Default)
                            .on_click(cx.listener(|workspace, _, _, cx| {
                                workspace.store.update(cx, |store, cx| store.load(cx))
                            }))
                            .child(cx.t("notes.retry")),
                    )
                }
            })
            .into_any_element()
    }

    /// A `<select>` as a menu: the current label, then the choices.
    fn select(
        &self,
        id: &'static str,
        current: String,
        choices: Vec<(Option<String>, String)>,
        pick: fn(&mut Self, Option<String>, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let this = cx.entity().downgrade();
        Menu::dropdown(
            id,
            move |_| {
                div()
                    .debug_selector(move || id.to_string())
                    .flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(px(6.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.popover)
                    .px(px(8.0))
                    .py(px(5.0))
                    .text_size(px(12.0))
                    .text_color(colors.foreground)
                    .cursor_pointer()
                    .child(div().flex_1().min_w_0().truncate().child(current.clone()))
                    .child(Icon::new("chevron-down").size(12.0))
                    .into_any_element()
            },
            move |_, _| {
                choices
                    .iter()
                    .map(|(value, label)| {
                        let (this, value) = (this.clone(), value.clone());
                        MenuEntry::Item(MenuItem::new(label.clone(), move |_, cx| {
                            let _ =
                                this.update(cx, |workspace, cx| pick(workspace, value.clone(), cx));
                        }))
                    })
                    .collect()
            },
        )
        .into_any_element()
    }
}
