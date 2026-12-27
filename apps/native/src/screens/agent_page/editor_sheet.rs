//! The agent's sheet as Synara's MateSheet draws it: a flat list where each
//! setting is a row with its value at the right that opens a menu —
//! "Especialidade" (projects, folders, skills), "Roda em" (the composer's
//! model picker), "Trabalho novo" and "Acesso" — then the instructions and
//! the rows of what takes effect at once (`agent_sheet`).

use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::agent_sheet::SheetMore;
use super::editor::{AgentEditor, EditorEvent, boxed, field};
use crate::i18n::Translate;
use crate::screens::composer::picker::model_menu;
use crate::theme::ActiveTheme;
use crate::ui::popover::PopoverSide;
use crate::ui::{Icon, Menu, MenuEntry, MenuItem};

/// A row's height (Synara's menu rows).
const ROW_HEIGHT: f32 = 40.0;

/// The skills of the projects an agent works in (DCC's and the ones in an
/// agent's own folder): name and description, each once, by name.
pub(crate) fn skill_options(roots: &[String]) -> Vec<(String, String)> {
    let mut options: Vec<(String, String)> = Vec::new();
    for root in roots {
        for skill in dcc_infra::skills::project_skills(root) {
            if !options.iter().any(|(name, _)| *name == skill.0) {
                options.push(skill);
            }
        }
    }
    options.sort_by(|a, b| a.0.cmp(&b.0));
    options
}

/// A row: its name at the left, what it holds at the right, a chevron.
fn row(
    id: &'static str,
    label: impl IntoElement,
    value: AnyElement,
    open: bool,
    cx: &gpui::App,
) -> gpui::Stateful<gpui::Div> {
    let colors = &cx.theme().colors;
    let hover = colors.foreground.opacity(0.04);
    div()
        .id(id)
        .debug_selector(move || id.into())
        .flex()
        .items_center()
        .gap(px(10.0))
        .h(px(ROW_HEIGHT))
        .px(px(12.0))
        .text_size(px(13.0))
        .text_color(colors.foreground)
        .cursor_pointer()
        .hover(move |row| row.bg(hover))
        .when(open, move |row| row.bg(hover))
        .child(div().flex_none().child(label))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .justify_end()
                .items_center()
                .gap(px(6.0))
                .text_color(colors.muted_foreground)
                .child(value),
        )
        .child(
            Icon::new("chevron-right")
                .size(12.0)
                .color(colors.muted_foreground),
        )
}

/// Rows in one box, a hairline between them.
fn menu_box(selector: &'static str, rows: Vec<AnyElement>, cx: &gpui::App) -> AnyElement {
    let colors = &cx.theme().colors;
    let count = rows.len();
    div()
        .debug_selector(move || selector.into())
        .flex()
        .flex_col()
        .rounded(px(10.0))
        .border_1()
        .border_color(colors.border)
        .overflow_hidden()
        .children(rows.into_iter().enumerate().map(|(index, row)| {
            div()
                .when(index + 1 < count, |row| {
                    row.border_b_1().border_color(colors.border)
                })
                .child(row)
        }))
        .into_any_element()
}

/// The value at the right of a row: the strong part and a quiet one.
fn value(strong: SharedString, quiet: Option<SharedString>, cx: &gpui::App) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .flex()
        .items_center()
        .gap(px(5.0))
        .min_w_0()
        .child(
            div()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.foreground)
                .child(strong),
        )
        .children(quiet.map(|quiet| div().flex_none().child(quiet)))
        .into_any_element()
}

impl AgentEditor {
    /// "Projetos": every project, or the ones picked, in a menu that checks.
    fn projects_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let names: Vec<String> = self
            .project_options
            .iter()
            .filter(|(id, _)| self.projects.contains(id))
            .map(|(_, name)| name.clone())
            .collect();
        // "Novo agente" starts with nothing picked; "Criar" without one
        // says so on the row (`editor_new`).
        let unpicked = !self.projects_chosen;
        let miss = unpicked && self.tried;
        let shown = if unpicked {
            let colors = cx.theme().colors.clone();
            div()
                .text_color(if miss {
                    colors.destructive
                } else {
                    colors.muted_foreground
                })
                .child(cx.t(if miss {
                    "agents.newAgent.projectsMissing"
                } else {
                    "agents.newAgent.pick"
                }))
                .into_any_element()
        } else {
            let shown = if names.is_empty() {
                cx.t("agents.sheet.allProjects")
            } else {
                SharedString::from(names.join(", "))
            };
            value(shown, None, cx)
        };
        let label = self.beside(
            cx.t("agents.editor.projects"),
            "agents.computers.projects",
            cx,
        );
        let editor = cx.entity().downgrade();
        let options = self.project_options.clone();
        let picked = self.projects.clone();
        let chosen = self.projects_chosen;
        let all = cx.t("agents.sheet.allProjects");
        Menu::dropdown(
            "agent-sheet-projects",
            {
                let cx_row = row("agent-sheet-projects-row", label, shown, false, cx)
                    .when(miss, |row| row.text_color(cx.theme().colors.destructive));
                move |_| cx_row.into_any_element()
            },
            move |_, _| {
                let check = |on: bool| if on { "✓" } else { "" };
                let mut entries = vec![MenuEntry::Item(
                    MenuItem::new(all.clone(), {
                        let editor = editor.clone();
                        move |_, cx| {
                            let _ = editor.update(cx, |editor, cx| {
                                editor.projects.clear();
                                editor.projects_chosen = true;
                                editor.fill_paths(cx);
                                cx.notify();
                            });
                        }
                    })
                    .trailing(check(chosen && picked.is_empty())),
                )];
                entries.push(MenuEntry::Separator);
                entries.extend(options.iter().map(|(id, name)| {
                    let on = picked.contains(id);
                    let (editor, id) = (editor.clone(), id.clone());
                    MenuEntry::Item(
                        MenuItem::new(name.clone(), move |_, cx| {
                            let _ = editor.update(cx, |editor, cx| {
                                editor.toggle_project(&id);
                                editor.projects_chosen = true;
                                editor.fill_paths(cx);
                                cx.notify();
                            });
                        })
                        .trailing(check(on)),
                    )
                }));
                entries
            },
        )
        .min_width(220.0)
        .into_any_element()
    }

    /// "Pastas": typed in place, as Synara's folder field.
    fn paths_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        div()
            .debug_selector(|| "agent-sheet-paths".into())
            .flex()
            .items_center()
            .gap(px(10.0))
            .h(px(ROW_HEIGHT))
            .px(px(12.0))
            .text_size(px(13.0))
            .text_color(colors.foreground)
            .child(div().flex_none().child(cx.t("agents.sheet.paths")))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_family("Geist Mono")
                    .text_size(px(11.5))
                    .text_color(colors.foreground)
                    .child(self.paths.clone()),
            )
            .into_any_element()
    }

    /// "Skills": the projects' skills, the ones it always applies checked.
    fn skills_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let shown: AnyElement = if self.skills.is_empty() {
            value(cx.t("agents.sheet.noSkills"), None, cx)
        } else {
            div()
                .flex()
                .gap(px(4.0))
                .min_w_0()
                .overflow_hidden()
                .children(self.skills.iter().map(|skill| {
                    div()
                        .flex_none()
                        .h(px(22.0))
                        .px(px(8.0))
                        .flex()
                        .items_center()
                        .rounded_full()
                        .border_1()
                        .border_color(colors.foreground.opacity(0.5))
                        .text_size(px(11.0))
                        .text_color(colors.foreground)
                        .child(skill.clone())
                }))
                .into_any_element()
        };
        let label = cx.t("agents.sheet.skills");
        let editor = cx.entity().downgrade();
        let options = self.skill_options.clone();
        let picked = self.skills.clone();
        let none = cx.t("agents.sheet.noProjectSkills");
        Menu::dropdown(
            "agent-sheet-skills",
            {
                let row = row("agent-sheet-skills-row", label, shown, false, cx);
                move |_| row.into_any_element()
            },
            move |_, _| {
                if options.is_empty() {
                    return vec![MenuEntry::Item(
                        MenuItem::new(none.clone(), |_, _| {}).disabled(true),
                    )];
                }
                options
                    .iter()
                    .map(|(name, description)| {
                        let (editor, name) = (editor.clone(), name.clone());
                        let on = picked.contains(&name);
                        let mut item = MenuItem::new(name.clone(), move |_, cx| {
                            let _ = editor.update(cx, |editor, cx| {
                                editor.toggle_skill(&name);
                                cx.notify();
                            });
                        })
                        .trailing(if on { "✓" } else { "" });
                        if !description.is_empty() {
                            let line: String = description.chars().take(80).collect();
                            item = item.detail(line);
                        }
                        MenuEntry::Item(item)
                    })
                    .collect()
            },
        )
        .min_width(260.0)
        .into_any_element()
    }

    pub(crate) fn toggle_skill(&mut self, name: &str) {
        if let Some(at) = self.skills.iter().position(|skill| skill == name) {
            self.skills.remove(at);
        } else if self.skills.len() < dcc_core::domain::agent_specialty::MAX_AGENT_SKILLS {
            self.skills.push(name.to_string());
        }
    }

    /// "Especialidade": what the Coordinator reads to pick who gets a request.
    pub(super) fn specialty(&self, cx: &mut Context<Self>) -> AnyElement {
        let rows = vec![
            self.projects_row(cx),
            self.paths_row(cx),
            self.skills_row(cx),
        ];
        field(
            cx.t("agents.sheet.specialty"),
            Some(cx.t("agents.sheet.specialtyHint")),
            menu_box("agent-sheet-specialty", rows, cx),
            cx,
        )
    }

    /// "Roda em", "Trabalho novo" and "Acesso".
    pub(super) fn how_box(&self, cx: &mut Context<Self>) -> AnyElement {
        let runs_on = {
            let model = self
                .model_label()
                .map(SharedString::from)
                .unwrap_or_else(|| self.summary(cx));
            let shown = value(model, self.effort_label(cx).map(SharedString::from), cx);
            let trigger = row(
                "agent-sheet-runs-on",
                self.beside(
                    cx.t("agents.editor.runsOn"),
                    "agents.computers.accounts",
                    cx,
                ),
                shown,
                false,
                cx,
            )
            .into_any_element();
            model_menu(self, "agent-runs-popover", trigger, PopoverSide::Bottom, cx)
        };
        let starts =
            {
                let shown = value(
                    cx.t(if self.auto_start_tasks {
                        "agents.sheet.startsAlone"
                    } else {
                        "agents.sheet.asksFirst"
                    }),
                    None,
                    cx,
                );
                let label = cx.t("agents.sheet.newWork");
                let editor = cx.entity().downgrade();
                let on = self.auto_start_tasks;
                let choices = [
                    (
                        true,
                        cx.t("agents.sheet.startsAlone"),
                        cx.t("agents.sheet.startsAloneDetail"),
                    ),
                    (
                        false,
                        cx.t("agents.sheet.asksFirst"),
                        cx.t("agents.sheet.asksFirstDetail"),
                    ),
                ];
                Menu::dropdown(
                    "agent-sheet-new-work",
                    {
                        let row = row("agent-sheet-new-work-row", label, shown, false, cx);
                        move |_| row.into_any_element()
                    },
                    move |_, _| {
                        choices
                            .iter()
                            .map(|(alone, name, detail)| {
                                let (editor, alone) = (editor.clone(), *alone);
                                MenuEntry::Item(
                                    MenuItem::new(name.clone(), move |_, cx| {
                                        let _ = editor.update(cx, |editor, cx| {
                                            editor.auto_start_tasks = alone;
                                            cx.notify();
                                        });
                                    })
                                    .detail(detail.clone())
                                    .trailing(if alone == on { "✓" } else { "" }),
                                )
                            })
                            .collect()
                    },
                )
                .min_width(280.0)
                .into_any_element()
            };
        let access = {
            let shown = value(
                cx.t(
                    if self.tool_access.is_full() && !self.tool_access.has_modes() {
                        "agents.sheet.accessDefault"
                    } else {
                        "agents.sheet.accessCustom"
                    },
                ),
                None,
                cx,
            );
            row(
                "agent-sheet-access",
                cx.t("agents.access.title"),
                shown,
                self.access_open,
                cx,
            )
            .on_click(cx.listener(|editor, _, _, cx| {
                editor.access_open = !editor.access_open;
                cx.notify();
            }))
            .into_any_element()
        };
        menu_box("agent-sheet-how", vec![runs_on, starts, access], cx)
    }

    /// The rows of what takes effect at once (the page fills them).
    pub(super) fn more_box(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.more.is_empty() {
            return None;
        }
        let rows = self
            .more
            .iter()
            .enumerate()
            .map(
                |(
                    index,
                    SheetMore {
                        view,
                        label,
                        value: held,
                    },
                )| {
                    let view = *view;
                    let id: &'static str = match index {
                        0 => "agent-sheet-more-0",
                        1 => "agent-sheet-more-1",
                        2 => "agent-sheet-more-2",
                        _ => "agent-sheet-more-3",
                    };
                    let shown = div().child(held.clone()).into_any_element();
                    row(id, label.clone(), shown, false, cx)
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(EditorEvent::More(view))))
                        .into_any_element()
                },
            )
            .collect();
        Some(menu_box("agent-sheet-more", rows, cx))
    }

    /// The instructions, five lines tall.
    pub(super) fn instructions(&self, cx: &mut Context<Self>) -> AnyElement {
        field(
            cx.t("agents.sheet.instructions"),
            Some(cx.t("agents.sheet.instructionsHint")),
            boxed(self.extra.clone().into_any_element(), cx)
                .debug_selector(|| "agent-editor-extra".into())
                .min_h(px(92.0))
                .py(px(8.0))
                .into_any_element(),
            cx,
        )
    }
}
