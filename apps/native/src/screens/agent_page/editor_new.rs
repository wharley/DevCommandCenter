//! "Novo agente" on one blank sheet (Synara #2661): the Editar sheet with
//! nothing picked — the face, name and "O que faz", its specialty, what it
//! runs on, how new work starts and its instructions. "Usar um modelo ▾"
//! beside the title fills only what the person has not changed
//! (`editor_templates`, `editor_fill`); a field it filled reads "do
//! modelo". "Criar agente" is always pressable: with something missing it
//! says what, under the field and at the foot, instead of staying grey.

use dcc_core::domain::agent_templates::template_draft;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::editor::{AgentEditor, EditorEvent, boxed, label};
use super::editor_fill::{Part, from_template};
use super::editor_role::Missing;
use super::team_computers::machine_args;
use crate::agent::AgentAvatarView;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Toaster, spinner};

impl AgentEditor {
    /// The blank fields' placeholders, set once when "Novo agente" opens.
    pub(super) fn blank_placeholders(&self, cx: &mut Context<Self>) {
        let name = cx.t("agents.editor.name");
        let role = cx.t("agents.newAgent.rolePlaceholder");
        let extra = cx.t("agents.newAgent.extraPlaceholder");
        self.name
            .update(cx, |input, cx| input.set_placeholder(name, cx));
        self.role
            .update(cx, |area, cx| area.set_placeholder(role, cx));
        self.extra
            .update(cx, |area, cx| area.set_placeholder(extra, cx));
    }

    /// Whether `part` holds what a template put there ("do modelo").
    fn from_template(&self, part: Part, cx: &gpui::App) -> bool {
        self.template.is_some()
            && from_template(
                &self.identity_now(cx),
                &self.filled,
                &Self::blank_identity(),
                part,
            )
    }

    /// A field's label with "do modelo" beside it when a template filled it.
    fn label_row(&self, text: SharedString, part: Option<Part>, cx: &gpui::App) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let mark = part.filter(|part| self.from_template(*part, cx)).map(|_| {
            div()
                .debug_selector(|| "agent-editor-from-template".into())
                .px(px(6.0))
                .rounded_full()
                .bg(colors.foreground.opacity(0.06))
                .text_size(px(10.5))
                .text_color(colors.muted_foreground)
                .child(cx.t("agents.newAgent.fromTemplate"))
        });
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(label(text, cx))
            .children(mark)
            .into_any_element()
    }

    /// The line under a field that "Criar" found missing.
    fn missing_line(text: SharedString, cx: &gpui::App) -> AnyElement {
        div()
            .text_size(px(11.0))
            .text_color(cx.theme().colors.destructive)
            .child(text)
            .into_any_element()
    }

    /// Nome beside "O que faz".
    fn new_identity(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let name_missing = self.tried && self.missing(cx).contains(&Missing::Name);
        let name = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(self.label_row(cx.t("agents.editor.name"), Some(Part::Name), cx))
            .child(
                boxed(self.name.clone().into_any_element(), cx)
                    .debug_selector(|| "agent-editor-name".into())
                    .h(px(32.0))
                    .flex()
                    .items_center()
                    .when(name_missing, |field| field.border_color(colors.destructive)),
            )
            .when(name_missing, |field| {
                field.child(Self::missing_line(cx.t("agents.newAgent.nameMissing"), cx))
            });
        let role = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(self.label_row(cx.t("agents.newAgent.role"), Some(Part::Role), cx))
            .child(
                boxed(self.role.clone().into_any_element(), cx)
                    .debug_selector(|| "agent-editor-role".into())
                    .min_h(px(32.0))
                    .py(px(6.0)),
            );
        div()
            .flex()
            .gap(px(10.0))
            .child(div().w(px(190.0)).flex_none().child(name))
            .child(div().flex_1().min_w_0().child(role))
            .into_any_element()
    }

    /// The members "Time de código" makes, in place of the face and name.
    fn team_members(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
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
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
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
            .into_any_element()
    }

    /// The instructions, with "do modelo" when a template filled them.
    fn new_instructions(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(self.label_row(cx.t("agents.sheet.instructions"), Some(Part::Extra), cx))
            .child(
                boxed(self.extra.clone().into_any_element(), cx)
                    .debug_selector(|| "agent-editor-extra".into())
                    .min_h(px(72.0))
                    .py(px(8.0)),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(cx.theme().colors.muted_foreground)
                    .child(cx.t("agents.sheet.instructionsHint")),
            )
            .into_any_element()
    }

    /// "Falta: nome e projeto", from what "Criar" found missing.
    fn missing_hint(&self, cx: &gpui::App) -> Option<SharedString> {
        let missing = self.missing(cx);
        if !self.tried || missing.is_empty() {
            return None;
        }
        let words: Vec<String> = missing
            .iter()
            .map(|part| {
                cx.t(match part {
                    Missing::Name => "agents.newAgent.missingName",
                    Missing::Projects => "agents.newAgent.missingProjects",
                })
                .to_string()
            })
            .collect();
        let list = match words.as_slice() {
            [one] => one.clone(),
            [rest @ .., last] => format!("{}{}{last}", rest.join(", "), cx.t("agents.suggest.and")),
            [] => String::new(),
        };
        Some(cx.t_with(
            "agents.newAgent.missing",
            &Args::default().with("list", list),
        ))
    }

    /// "Criar agente" (or "Criar os N"): what is missing shows, else it
    /// creates.
    fn press_create(&mut self, cx: &mut Context<Self>) {
        if !self.missing(cx).is_empty() || !self.can_save(cx) {
            self.tried = true;
            cx.notify();
            return;
        }
        if self.team {
            self.create_team(cx);
        } else {
            self.save(cx);
        }
    }

    /// The sheet.
    pub(super) fn new_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .children(self.place_field(cx));
        body = if self.team {
            body.child(self.team_members(cx))
        } else {
            body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.0))
                    .child(AgentAvatarView::new(
                        "agent-editor-avatar",
                        &self.avatar,
                        None,
                        64.0,
                    ))
                    .child(div().flex_1().min_w_0().child(self.look_rows(cx))),
            )
            .child(self.new_identity(cx))
        };
        body = body.child(self.specialty(cx)).child(self.how_box(cx));
        if self.access_open {
            body = body.child(self.access_field(cx));
        }
        if !self.team {
            body = body.child(self.new_instructions(cx));
        }
        let saving = self.saving;
        let missing = self.missing_hint(cx);
        let create_label = if self.team {
            cx.t_with(
                "agents.newAgent.createTeam",
                &Args::count(self.team_missing(cx).len() as i64),
            )
        } else {
            match self.home_name() {
                Some(machine) => cx.t_with("agents.computers.create", &machine_args(machine)),
                None => cx.t("agents.newAgent.createAgent"),
            }
        };
        let foot_hint = div()
            .debug_selector(|| "agent-editor-foot-hint".into())
            .flex_1()
            .min_w_0()
            .text_size(px(11.5))
            .text_color(if missing.is_some() {
                colors.destructive
            } else {
                colors.muted_foreground
            })
            .child(missing.unwrap_or_else(|| cx.t("agents.newAgent.startHint")));
        div()
            .debug_selector(|| "agent-editor".into())
            .mx_auto()
            .w_full()
            .max_w(px(600.0))
            .rounded(px(14.0))
            .border_1()
            .border_color(colors.border)
            .bg(colors.card)
            .shadow_md()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(20.0))
                    .pt(px(16.0))
                    .pb(px(4.0))
                    .child(
                        div()
                            .debug_selector(|| "agent-editor-heading".into())
                            .flex_1()
                            .text_size(px(17.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.foreground)
                            .child(cx.t("agents.newAgent.title")),
                    )
                    .child(self.template_menu(cx)),
            )
            .child(div().px(px(20.0)).pt(px(12.0)).pb(px(20.0)).child(body))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(16.0))
                    .py(px(10.0))
                    .border_t_1()
                    .border_color(colors.border)
                    .child(foot_hint)
                    .child(
                        Button::new("agent-editor-cancel")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Default)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(EditorEvent::Closed)))
                            .child(cx.t("agents.editor.cancel")),
                    )
                    .child(
                        Button::new("agent-editor-save")
                            .size(ButtonSize::Default)
                            .disabled(saving)
                            .on_click(cx.listener(|editor, _, _, cx| editor.press_create(cx)))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .when(saving, |label| {
                                        label.child(spinner("agent-editor-saving", 16.0))
                                    })
                                    .child(div().max_w(px(260.0)).truncate().child(create_label)),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// "Criar os N": each member missing, from its template, with where it
    /// works and how it starts as picked here; the first one shows.
    pub(crate) fn create_team(&mut self, cx: &mut Context<Self>) {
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
                draft["name"] = template.name.into();
                draft["role"] = cx
                    .t(&format!("agents.templates.{id}.does"))
                    .to_string()
                    .into();
                draft["extraInstructions"] = template.role.into();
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
                        ids.push(api.create_here(draft)?);
                    }
                    api.read_back();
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
