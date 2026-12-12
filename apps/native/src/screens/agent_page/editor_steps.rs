//! "Novo agente" in three steps (Synara's New mate, the mockup's sheet),
//! one question per screen under a thin progress line: "Quem é?" (face,
//! name, what it does, shape, color, or a template / the code team), "Onde
//! trabalha?" (projects, what it runs on) and "Como começa?" (on its own or
//! asking first, and extra instructions). Only the name and the role are
//! required; what it may use starts at the default and is changed in
//! "Editar". Nothing exists until "Criar".

use dcc_core::domain::agent_templates::template_draft;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px, relative};

use super::editor::{AgentEditor, EditorEvent, boxed, field};
use crate::agent::AgentAvatarView;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Toaster, spinner};

/// The steps of "Novo agente".
pub(crate) const NEW_AGENT_STEPS: usize = 3;

impl AgentEditor {
    /// "Continuar" holds until the first step has what an agent needs.
    fn step_ready(&self, cx: &gpui::App) -> bool {
        self.step > 0 || self.team || self.can_save(cx)
    }

    fn go(&mut self, step: usize, cx: &mut Context<Self>) {
        self.step = step.min(NEW_AGENT_STEPS - 1);
        cx.notify();
    }

    /// The sheet, on its step.
    pub(super) fn steps_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let step = self.step;
        let (title, body) = match step {
            0 => (cx.t("agents.newAgent.who"), self.step_who(cx)),
            1 => (cx.t("agents.newAgent.where"), self.step_where(cx)),
            _ => (cx.t("agents.newAgent.start"), self.step_start(cx)),
        };
        let next_hint = match step {
            0 => Some(cx.t("agents.newAgent.afterWho")),
            1 => Some(cx.t("agents.newAgent.afterWhere")),
            _ => None,
        };
        let last = step + 1 == NEW_AGENT_STEPS;
        let saving = self.saving;
        let primary_label = if !last {
            cx.t("agents.newAgent.continue")
        } else if self.team {
            cx.t_with(
                "agents.newAgent.createTeam",
                &Args::count(self.team_missing(cx).len() as i64),
            )
        } else {
            cx.t_with(
                "agents.newAgent.create",
                &Args::default().with("name", self.name.read(cx).text().trim().to_string()),
            )
        };
        let ready = self.step_ready(cx);
        let primary = Button::new(if last {
            "agent-editor-save"
        } else {
            "agent-editor-next"
        })
        .size(ButtonSize::Default)
        .disabled(!ready || saving)
        .on_click(cx.listener(move |editor, _, _, cx| {
            if last {
                if editor.team {
                    editor.create_team(cx);
                } else {
                    editor.save(cx);
                }
            } else {
                editor.go(step + 1, cx);
            }
        }))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .when(saving, |label| {
                    label.child(spinner("agent-editor-saving", 16.0))
                })
                .child(primary_label),
        );
        let back = if step == 0 {
            Button::new("agent-editor-cancel")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Default)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(EditorEvent::Closed)))
                .child(cx.t("agents.editor.cancel"))
        } else {
            Button::new("agent-editor-prev")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Default)
                .on_click(cx.listener(move |editor, _, _, cx| editor.go(step - 1, cx)))
                .child(cx.t("agents.newAgent.back"))
        };
        div()
            .debug_selector(|| "agent-editor".into())
            .mx_auto()
            .w_full()
            .max_w(px(560.0))
            .rounded(px(14.0))
            .border_1()
            .border_color(colors.border)
            .bg(colors.card)
            .overflow_hidden()
            .shadow_md()
            .child(
                div().h(px(3.0)).w_full().bg(colors.border).child(
                    div()
                        .debug_selector(|| "agent-editor-progress".into())
                        .h_full()
                        .w(relative((step + 1) as f32 / NEW_AGENT_STEPS as f32))
                        .bg(colors.foreground),
                ),
            )
            .child(
                div()
                    .px(px(20.0))
                    .pt(px(16.0))
                    .pb(px(20.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(colors.muted_foreground)
                            .child(
                                cx.t_with(
                                    "agents.newAgent.stepOf",
                                    &Args::default()
                                        .with("current", (step + 1).to_string())
                                        .with("total", NEW_AGENT_STEPS.to_string()),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .debug_selector(|| "agent-editor-heading".into())
                            .mt(px(2.0))
                            .mb(px(14.0))
                            .text_size(px(18.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.foreground)
                            .child(title),
                    )
                    .child(body),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(16.0))
                    .py(px(10.0))
                    .border_t_1()
                    .border_color(colors.border)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(colors.muted_foreground)
                            .children(next_hint),
                    )
                    .child(back)
                    .child(primary),
            )
            .into_any_element()
    }

    /// "Quem é?": the face beside name and role, shape, color, templates.
    fn step_who(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let templates = field(
            cx.t("agents.templates.title"),
            None,
            self.template_chips(cx),
            cx,
        );
        if self.team {
            let faces: Vec<AnyElement> = self
                .team_missing(cx)
                .into_iter()
                .filter_map(|id| {
                    let name = cx.t(&format!("agents.templates.{id}.name"));
                    let draft = template_draft(id, &name)?;
                    Some(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(6.0))
                            .w(px(96.0))
                            .child(AgentAvatarView::new(
                                SharedString::from(format!("agent-editor-member-{id}")),
                                &draft.avatar,
                                None,
                                48.0,
                            ))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(name),
                            )
                            .into_any_element(),
                    )
                })
                .collect();
            return div()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(
                    div()
                        .debug_selector(|| "agent-editor-team-members".into())
                        .flex()
                        .justify_center()
                        .gap(px(8.0))
                        .children(faces),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(colors.muted_foreground)
                        .child(cx.t("agents.newAgent.teamHint")),
                )
                .child(templates)
                .into_any_element();
        }
        let role = self.agent.preset.is_none().then(|| {
            field(
                cx.t("agents.newAgent.role"),
                None,
                boxed(self.role.clone().into_any_element(), cx)
                    .debug_selector(|| "agent-editor-role".into())
                    .min_h(px(64.0))
                    .py(px(8.0))
                    .into_any_element(),
                cx,
            )
        });
        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(16.0))
                    .child(div().flex().flex_none().w(px(84.0)).justify_center().child(
                        AgentAvatarView::new("agent-editor-avatar", &self.avatar, None, 72.0),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(field(
                                cx.t("agents.editor.name"),
                                None,
                                boxed(self.name.clone().into_any_element(), cx)
                                    .debug_selector(|| "agent-editor-name".into())
                                    .h(px(32.0))
                                    .flex()
                                    .items_center()
                                    .into_any_element(),
                                cx,
                            ))
                            .children(role),
                    ),
            )
            .child(field(
                cx.t("agents.newAgent.shape"),
                None,
                self.look_shapes(cx),
                cx,
            ))
            .child(field(
                cx.t("agents.newAgent.color"),
                None,
                self.look_colors(cx),
                cx,
            ))
            .child(templates)
            .into_any_element()
    }

    /// "Onde trabalha?": its projects and what it runs on.
    fn step_where(&mut self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(field(
                cx.t("agents.editor.projects"),
                Some(cx.t("agents.editor.projectsHint")),
                self.project_chips(cx),
                cx,
            ))
            .child(self.paths_field(cx))
            .child(field(
                cx.t("agents.editor.runsOn"),
                Some(cx.t("agents.editor.runsOnHint")),
                self.runs_on_field(cx),
                cx,
            ))
            .into_any_element()
    }

    /// "Como começa?": on its own or asking first, and its instructions.
    fn step_start(&mut self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(self.switch_row(
                "agent-editor-auto-start",
                cx.t("agents.editor.autoStart"),
                cx.t("agents.editor.autoStartHint"),
                self.auto_start_tasks,
                |editor, on| editor.auto_start_tasks = on,
                cx,
            ))
            .child(field(
                cx.t("agents.editor.extra"),
                Some(cx.t("agents.editor.extraHint")),
                boxed(self.extra.clone().into_any_element(), cx)
                    .debug_selector(|| "agent-editor-extra".into())
                    .min_h(px(80.0))
                    .py(px(8.0))
                    .into_any_element(),
                cx,
            ))
            .into_any_element()
    }

    /// "Criar os 3": each member missing, from its template, with where it
    /// works and how it starts as picked here; the first one shows.
    fn create_team(&mut self, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(api) = self.api.clone() else {
            Toaster::error(cx.t("native.desktopClosed"), cx);
            return;
        };
        let shared = self.draft(cx);
        let drafts: Vec<serde_json::Value> = self
            .team_missing(cx)
            .into_iter()
            .filter_map(|id| {
                let name = cx.t(&format!("agents.templates.{id}.name"));
                let template = template_draft(id, &name)?;
                let mut draft = shared.clone();
                // As one template picked: its line, then its guidance and
                // what the person wrote here.
                let mine = shared["extraInstructions"].as_str().unwrap_or("").trim();
                let extra = if mine.is_empty() {
                    template.role
                } else {
                    format!("{}\n\n{mine}", template.role)
                };
                draft["name"] = template.name.into();
                draft["role"] = cx
                    .t(&format!("agents.templates.{id}.does"))
                    .to_string()
                    .into();
                draft["extraInstructions"] = extra.into();
                draft["kickoffPrompt"] = template.kickoff_prompt.into();
                draft["avatar"] = serde_json::to_value(&template.avatar).ok()?;
                // Each one its own part of the code, in the projects picked.
                draft["paths"] = serde_json::json!(self.paths_for(id));
                Some(draft)
            })
            .collect();
        if drafts.is_empty() {
            return;
        }
        self.saving = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let made = cx
                .background_executor()
                .spawn(async move {
                    let mut ids = Vec::new();
                    for draft in &drafts {
                        ids.push(api.create_agent(draft)?);
                    }
                    Ok::<_, crate::data::desktop_api::ApiError>(ids)
                })
                .await;
            let _ = this.update(cx, |editor, cx| {
                editor.saving = false;
                match made {
                    Ok(ids) => {
                        if let Some(first) = ids.into_iter().next() {
                            cx.emit(EditorEvent::Created(first));
                        }
                        cx.emit(EditorEvent::Closed);
                    }
                    Err(error) => Toaster::error(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext, Modifiers, TestAppContext, WindowAppearance};

    use super::super::editor::AgentEditor;
    use super::super::editor_role::blank_agent;
    use crate::theme::{Theme, ThemePreference};

    #[gpui::test]
    fn the_code_team_makes_only_the_members_missing(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
            crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
            crate::ui::text_input::bind_keys(cx);
        });
        let (port, desktop) = crate::test_support::fake_desktop_answers(vec![
            (200, r#"{"agent":{"id":"a-front"}}"#.into()),
            (200, r#"{"agent":{"id":"a-qa"}}"#.into()),
        ]);
        let (editor, cx) = cx.add_window_view(|window, cx| {
            let backend = blank_agent().avatar;
            AgentEditor::new(blank_agent(), Vec::new(), window, cx)
                .with_projects(vec![("p-shop".into(), "Shop".into())])
                .with_project_folders(vec![("p-shop".into(), shop_folders())])
                .with_teammates(vec![("a-back".into(), "Backend".into(), backend)])
        });
        cx.simulate_resize(gpui::size(gpui::px(1100.0), gpui::px(2400.0)));
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
            let at = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector}"));
            cx.simulate_click(at.center(), Modifiers::none());
            cx.run_until_parked();
        };
        click(cx, "agent-editor-team");
        // Backend is there already: Frontend and QA are made.
        editor.read_with(cx, |editor, cx| {
            assert_eq!(editor.team_missing(cx), ["frontend", "qa"]);
        });
        click(cx, "agent-editor-next");
        editor.update(cx, |editor, _| {
            editor.projects = vec!["p-shop".into()];
            editor.auto_start_tasks = true;
        });
        click(cx, "agent-editor-next");
        editor.update(cx, |editor, _| {
            editor.api = Some(crate::data::desktop_api::DesktopApi::new(port, "k"));
        });
        click(cx, "agent-editor-save");
        assert!(
            crate::test_support::desktop_done(&desktop, || cx.run_until_parked()),
            "the desktop never got both calls"
        );
        let seen = desktop.join().unwrap();
        let bodies: Vec<serde_json::Value> = seen
            .iter()
            .map(|(_, body)| serde_json::from_str(body).unwrap())
            .collect();
        assert_eq!(bodies[0]["name"], "Frontend");
        assert_eq!(bodies[0]["avatar"]["shape"], "drop");
        // Each with its own part of the shop; QA has no folder of its kind.
        assert_eq!(bodies[0]["paths"], serde_json::json!(["apps/web/**"]));
        assert_eq!(bodies[1]["paths"], serde_json::json!([]));
        assert_eq!(bodies[1]["name"], "QA");
        assert_eq!(bodies[1]["role"], "Testa e confere as mudanças, com prova");
        assert!(
            bodies[1]["extraInstructions"]
                .as_str()
                .unwrap()
                .contains("never fix")
        );
        for body in &bodies {
            assert_eq!(body["projects"], serde_json::json!(["p-shop"]));
            assert_eq!(body["autoStartTasks"], true);
        }
    }

    fn shop_folders() -> dcc_core::domain::agent_suggestions::ProjectFolders {
        dcc_core::domain::agent_suggestions::ProjectFolders {
            top: vec!["apps".into(), "api".into()],
            apps: vec!["web".into()],
            workflows: false,
        }
    }

    #[gpui::test]
    fn a_template_fills_its_folders_and_what_the_person_typed_stays(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
            crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
            crate::ui::text_input::bind_keys(cx);
        });
        let site = dcc_core::domain::agent_suggestions::ProjectFolders {
            top: vec!["web".into()],
            ..Default::default()
        };
        let (editor, cx) = cx.add_window_view(|window, cx| {
            AgentEditor::new(blank_agent(), Vec::new(), window, cx)
                .with_projects(vec![
                    ("p-shop".into(), "Shop".into()),
                    ("p-site".into(), "Site".into()),
                ])
                .with_project_folders(vec![
                    ("p-shop".into(), shop_folders()),
                    ("p-site".into(), site),
                ])
        });
        cx.run_until_parked();
        let paths = |cx: &mut gpui::VisualTestContext| {
            editor.read_with(cx, |editor, cx| editor.paths.read(cx).text().to_string())
        };
        // Every project: the frontend of both.
        editor.update(cx, |editor, cx| editor.apply_template(Some("frontend"), cx));
        assert_eq!(paths(cx), "apps/web/**, web/**");
        // One project picked: its folders only; Backend, its own.
        editor.update(cx, |editor, cx| {
            editor.toggle_project("p-shop");
            editor.fill_paths(cx);
        });
        assert_eq!(paths(cx), "apps/web/**");
        // On "Onde trabalha?", the field is as wide as its box.
        editor.update(cx, |editor, cx| editor.go(1, cx));
        cx.run_until_parked();
        let field = cx.debug_bounds("agent-editor-paths").unwrap();
        let input = cx.debug_bounds("agent-editor-paths-input").unwrap();
        assert!(f32::from(input.size.width) > f32::from(field.size.width) * 0.8);
        editor.update(cx, |editor, cx| editor.apply_template(Some("backend"), cx));
        assert_eq!(paths(cx), "api/**");
        // Typed by the person: another template leaves it.
        editor.update(cx, |editor, cx| {
            editor
                .paths
                .update(cx, |input, cx| input.set_text("packages/api/**", cx));
            editor.apply_template(Some("frontend"), cx);
        });
        assert_eq!(paths(cx), "packages/api/**");
    }
}
