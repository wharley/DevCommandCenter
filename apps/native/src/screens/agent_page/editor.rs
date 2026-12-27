//! The agent's form: "Novo agente" is one blank sheet (`editor_new`); an
//! agent on the team changes it in its sheet (`agent_sheet`, Synara's
//! MateSheet) — its look, name and role, its specialty, what it runs on,
//! whether it starts by itself, what it may use and its instructions
//! (`editor_sheet`). DCC's agents keep their role; the Coordinator keeps its
//! name, look and projects too.

use dcc_core::domain::agent::AgentAvatar;
use dcc_core::domain::agent_guide::GUIDE_PRESET;
use dcc_core::domain::provider::ProviderDescriptor;
use gpui::{
    AnyElement, AppContext, Context, Entity, EventEmitter, FontWeight, IntoElement, Render,
    SharedString, Subscription, Window, div, prelude::*, px,
};
use serde_json::json;

use crate::agent::AgentAvatarView;
use crate::data::agent_place::{machine_of, on_machine, own};
use crate::data::agents::AgentRecord;
use crate::data::desktop_api::{ApiError, DesktopApi, encode};
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::text_input::{TextInput, TextInputEvent};
use crate::ui::{
    Button, ButtonSize, ButtonVariant, TextArea, TextAreaEvent, Toaster, dialog_footer,
    dialog_footer_split, spinner,
};

pub enum EditorEvent {
    Closed,
    /// Saved: the agents are read again.
    Saved,
    /// "Novo agente" saved: its id, for the page to show it.
    Created(String),
    /// "Excluir agente": it left the team (`editor_delete`).
    Deleted,
    /// A row at the end of the sheet: what takes effect at once.
    More(super::agent_sheet::SheetView),
}

impl DesktopApi {
    /// `agents_save`
    pub fn save_agent(&self, id: &str, draft: &serde_json::Value) -> Result<(), ApiError> {
        self.post(&format!("/api/v1/agents/{}", encode(own(id))), draft)
            .map(|_| ())
    }

    /// "Novo agente": the new agent's id.
    pub fn create_agent(&self, draft: &serde_json::Value) -> Result<String, ApiError> {
        let answer = self.post("/api/v1/agents", draft)?;
        answer["agent"]["id"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| ApiError::Failed("the new agent has no id".to_string()))
    }

    /// The same, its id as this app names it: a machine's says which.
    pub(super) fn create_here(&self, draft: &serde_json::Value) -> Result<String, ApiError> {
        let id = self.create_agent(draft)?;
        Ok(match self.machine() {
            Some(machine) => on_machine(machine, &id),
            None => id,
        })
    }
}

pub struct AgentEditor {
    pub(crate) agent: AgentRecord,
    pub(crate) name: Entity<TextInput>,
    pub(crate) extra: Entity<TextArea>,
    /// The role and what a call asks first, for an agent of the person's.
    pub(crate) role: Entity<TextArea>,
    pub(crate) kickoff: Entity<TextArea>,
    pub(crate) avatar: AgentAvatar,
    pub(crate) provider_id: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) effort: Option<String>,
    /// The projects it works in; empty: every project.
    pub(crate) projects: Vec<String>,
    /// Every project to pick from: id and name.
    pub(crate) project_options: Vec<(String, String)>,
    pub(crate) offer: bool,
    /// The template "Novo agente" started from, if any.
    pub(crate) template: Option<&'static str>,
    /// What the blank form or the last template put in each field
    /// (`editor_fill`).
    pub(crate) filled: super::editor_fill::Identity,
    /// "Novo agente": a project (or "Todos os projetos") was picked.
    pub(crate) projects_chosen: bool,
    /// "Criar" was pressed with something missing: it shows by its field.
    pub(crate) tried: bool,
    /// "Time de código" picked: the missing members are made at once.
    pub(crate) team: bool,
    /// Tokens a month; none: no limit.
    pub(crate) monthly_token_limit: Option<u64>,
    /// What it may use (`editor_access`).
    pub(crate) tool_access: dcc_core::domain::agent_access::ToolAccess,
    /// "Pode começar tarefas sozinho".
    pub(crate) auto_start_tasks: bool,
    /// "Pode chamar sozinho" (`editor_chain`) and who it may pick from.
    pub(crate) may_call: Vec<String>,
    pub(crate) teammates: Vec<super::editor_chain::Teammate>,
    /// The person's connectors, by id and name.
    pub(crate) connector_names: Vec<(String, String)>,
    pub(super) catalog: Vec<ProviderDescriptor>,
    /// "Roda em": the composer's own model picker (`runs_on`).
    pub(crate) picker: crate::screens::composer::picker::PickerState,
    /// The account picked on a tab before its model: (tab, account).
    pub(crate) tab_account: Option<(String, Option<String>)>,
    /// The ⭐ models, shared with the composer.
    pub(crate) favorites: Vec<crate::data::model_picker::ModelFavorite>,
    /// The account it runs on (none: the system login) and the ones known.
    pub(crate) account_id: Option<String>,
    pub(crate) accounts: Vec<dcc_core::domain::provider::ProviderAccount>,
    pub(crate) saving: bool,
    /// Only "Roda em", as a pill in the team's conversation (`runs_on_pill`).
    pub(crate) pill: bool,
    /// "Excluir agente" asked, and while it goes (`editor_delete`).
    pub(crate) confirm_delete: bool,
    pub(crate) deleting: bool,
    pub(crate) api: Option<DesktopApi>,
    /// "Pastas": `apps/web/**, packages/ui/**` (`agent_specialty`).
    pub(crate) paths: Entity<TextInput>,
    /// What "Pastas" was last filled with by a template (`editor_paths`),
    /// and the scan of each project it reads.
    pub(crate) paths_filled: String,
    pub(crate) project_folders: Vec<(String, dcc_core::domain::agent_suggestions::ProjectFolders)>,
    /// The skills it always applies, and the projects' skills to pick from.
    pub(crate) skills: Vec<String>,
    pub(crate) skill_options: Vec<(String, String)>,
    /// The rows of what takes effect at once, from the page.
    pub(crate) more: Vec<super::agent_sheet::SheetMore>,
    /// "Acesso" opened under its row.
    pub(crate) access_open: bool,
    /// The computer it lives on, and the ones it may (`editor_place`).
    pub(crate) home: super::editor_place::Home,
    _inputs: Vec<Subscription>,
}

impl EventEmitter<EditorEvent> for AgentEditor {}

pub(super) fn label(text: SharedString, cx: &gpui::App) -> AnyElement {
    div()
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(cx.theme().colors.foreground)
        .child(text)
        .into_any_element()
}

fn hint(text: SharedString, cx: &gpui::App) -> AnyElement {
    div()
        .text_size(px(11.0))
        .line_height(px(17.9))
        .text_color(cx.theme().colors.muted_foreground)
        .child(text)
        .into_any_element()
}

/// `Field`: the label, the control, the hint.
pub(super) fn field(
    label_text: SharedString,
    hint_text: Option<SharedString>,
    control: AnyElement,
    cx: &gpui::App,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(label(label_text, cx))
        .child(control)
        .children(hint_text.map(|text| hint(text, cx)))
        .into_any_element()
}

pub(super) fn boxed(input: AnyElement, cx: &gpui::App) -> gpui::Div {
    let colors = &cx.theme().colors;
    div()
        .w_full()
        .rounded(px(8.0))
        .border_1()
        .border_color(colors.input)
        .px(px(10.0))
        .text_size(px(14.0))
        .child(input)
}

impl AgentEditor {
    pub fn new(
        agent: AgentRecord,
        catalog: Vec<ProviderDescriptor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| TextInput::new(window, cx).with_max_len(60));
        name.update(cx, |input, cx| input.set_text(agent.name.clone(), cx));
        let extra = cx.new(|cx| TextArea::new(window, cx));
        extra.update(cx, |area, cx| area.set_text(&agent.extra_instructions, cx));
        let role = cx.new(|cx| TextArea::new(window, cx));
        role.update(cx, |area, cx| area.set_text(&agent.role, cx));
        let kickoff = cx.new(|cx| TextArea::new(window, cx));
        kickoff.update(cx, |area, cx| area.set_text(&agent.kickoff_prompt, cx));
        let paths = cx.new(|cx| {
            TextInput::new(window, cx)
                .with_max_len(2000)
                .with_placeholder("apps/web/**, packages/ui/**")
        });
        paths.update(cx, |input, cx| input.set_text(agent.paths.join(", "), cx));
        let multiline = |_: &mut Self,
                         area: Entity<TextArea>,
                         event: &TextAreaEvent,
                         cx: &mut Context<Self>| {
            match event {
                // Instructions run over lines: Enter is a new one.
                TextAreaEvent::Submitted => area.update(cx, |area, cx| area.insert("\n", cx)),
                TextAreaEvent::Changed => cx.notify(),
                _ => {}
            }
        };
        let inputs = vec![
            cx.subscribe(&role, multiline),
            cx.subscribe(&kickoff, multiline),
            cx.subscribe(&name, |_, _, event, cx| {
                if matches!(event, TextInputEvent::Changed) {
                    cx.notify();
                }
            }),
            cx.subscribe(&paths, |_, _, event, cx| {
                if matches!(event, TextInputEvent::Changed) {
                    cx.notify();
                }
            }),
            cx.subscribe(&extra, |_, area, event, cx| match event {
                // Instructions run over lines: Enter is a new one.
                TextAreaEvent::Submitted => area.update(cx, |area, cx| area.insert("\n", cx)),
                TextAreaEvent::Changed => cx.notify(),
                _ => {}
            }),
        ];
        // Its computer's: a machine's models and accounts are read from it.
        let agent_id = agent.id.clone();
        let machine = machine_of(&agent_id).map(str::to_string);
        let api = if cfg!(test) { None } else { DesktopApi::load() };
        let editor = Self {
            avatar: agent.avatar.clone(),
            provider_id: agent.provider_id.clone(),
            model: agent.model.clone(),
            effort: agent.effort.clone(),
            projects: agent.projects.clone(),
            project_options: Vec::new(),
            offer: !agent.offer_prompt.trim().is_empty(),
            template: None,
            filled: Self::blank_identity(),
            projects_chosen: !agent.id.is_empty() || !agent.projects.is_empty(),
            tried: false,
            team: false,
            monthly_token_limit: agent.monthly_token_limit,
            tool_access: agent.tool_access.clone(),
            auto_start_tasks: agent.auto_start_tasks,
            may_call: agent.may_call.clone(),
            account_id: agent.account_id.clone(),
            skills: agent.skills.clone(),
            skill_options: Vec::new(),
            paths_filled: String::new(),
            project_folders: Vec::new(),
            more: Vec::new(),
            access_open: false,
            paths,
            teammates: Vec::new(),
            connector_names: Vec::new(),
            agent,
            name,
            extra,
            role,
            kickoff,
            catalog,
            picker: crate::screens::composer::picker::PickerState::new(window, cx),
            tab_account: None,
            favorites: crate::screens::composer::picker_composer::saved_favorites()
                .unwrap_or_default(),
            accounts: match machine {
                Some(_) => Vec::new(),
                None => crate::data::account_selection::known().unwrap_or_default(),
            },
            saving: false,
            pill: false,
            confirm_delete: false,
            deleting: false,
            api: api.map(|api| api.of_agent(&agent_id)),
            home: super::editor_place::Home {
                read: machine.is_none(),
                machine,
                ..Default::default()
            },
            _inputs: inputs,
        };
        editor.load_connectors(cx);
        if editor.is_new() {
            editor.blank_placeholders(cx);
        }
        editor
    }

    /// The projects' skills it can pick from (`editor_sheet::skill_options`).
    /// A skill it keeps that is no longer in its projects still shows, so
    /// it can be dropped.
    pub(crate) fn with_skill_options(mut self, options: Vec<(String, String)>) -> Self {
        self.set_skill_options(options);
        self
    }

    pub(super) fn set_skill_options(&mut self, options: Vec<(String, String)>) {
        self.skill_options = options;
        for skill in self.skills.clone() {
            if !self.skill_options.iter().any(|(name, _)| *name == skill) {
                self.skill_options.push((skill, String::new()));
            }
        }
    }

    /// The projects the person can pick; a project the agent keeps that is
    /// no longer in DCC still shows, so it can be dropped.
    pub(crate) fn with_projects(mut self, mut options: Vec<(String, String)>) -> Self {
        for project in &self.projects {
            if !options.iter().any(|(id, _)| id == project) {
                options.push((project.clone(), project.clone()));
            }
        }
        self.project_options = options;
        self
    }

    /// `ResidentAgentDraft`: the role and the call stay as stored.
    pub(crate) fn draft(&self, cx: &gpui::App) -> serde_json::Value {
        let offer = if self.offer {
            if self.agent.offer_prompt.trim().is_empty() {
                cx.t("agents.presets.reviewerOffer").to_string()
            } else {
                self.agent.offer_prompt.clone()
            }
        } else {
            String::new()
        };
        let extra: String = self.extra.read(cx).text().chars().take(2000).collect();
        // A built-in agent's role is DCC's; the person writes their own's.
        let (role, kickoff) = if self.agent.preset.is_none() {
            (
                self.role.read(cx).text().trim().to_string(),
                self.kickoff.read(cx).text().trim().to_string(),
            )
        } else {
            (self.agent.role.clone(), self.agent.kickoff_prompt.clone())
        };
        json!({
            "name": self.name.read(cx).text().trim(),
            "role": role,
            "kickoffPrompt": kickoff,
            "offerPrompt": offer,
            "extraInstructions": extra,
            "providerId": self.provider_id,
            "model": self.model,
            "effort": self.effort,
            "avatar": self.avatar,
            "projects": self.projects,
            "monthlyTokenLimit": self.monthly_token_limit,
            "toolAccess": self.tool_access,
            "autoStartTasks": self.auto_start_tasks,
            "mayCall": self.may_call.iter().map(|id| own(id)).collect::<Vec<_>>(),
            "accountId": self.account_id,
            "paths": dcc_core::domain::agent_specialty::split_paths(self.paths.read(cx).text()),
            "skills": self.skills,
        })
    }

    pub(crate) fn save(&mut self, cx: &mut Context<Self>) {
        if self.saving || !self.can_save(cx) {
            return;
        }
        let Some(api) = self.api.clone() else {
            Toaster::error(cx.t("native.desktopClosed"), cx);
            return;
        };
        let (id, draft) = (self.agent.id.clone(), self.draft(cx));
        self.saving = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let saved = cx
                .background_executor()
                .spawn(async move {
                    let created = if id.is_empty() {
                        Some(api.create_here(&draft)?)
                    } else {
                        api.save_agent(&id, &draft)?;
                        None
                    };
                    api.read_back();
                    Ok::<_, ApiError>(created)
                })
                .await;
            let _ = this.update(cx, |editor, cx| {
                editor.saving = false;
                match saved {
                    Ok(created) => {
                        cx.emit(match created {
                            Some(id) => EditorEvent::Created(id),
                            None => EditorEvent::Saved,
                        });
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

impl Render for AgentEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.pill {
            return self.runs_on_pill(cx);
        }
        // "Novo agente" is the same sheet, blank (`editor_new`).
        if self.is_new() {
            return self.new_view(cx);
        }
        self.sheet_view(cx)
    }
}

impl AgentEditor {
    /// "Nome" and, for the person's own agent, "Papel"; DCC's agents keep
    /// theirs, shown quiet.
    fn identity(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let name = field(
            cx.t("agents.editor.name"),
            None,
            boxed(self.name.clone().into_any_element(), cx)
                .debug_selector(|| "agent-editor-name".into())
                .h(px(32.0))
                .flex()
                .items_center()
                .into_any_element(),
            cx,
        );
        let role = if self.agent.preset.is_none() {
            boxed(self.role.clone().into_any_element(), cx)
                .debug_selector(|| "agent-editor-role".into())
                .min_h(px(32.0))
                .py(px(6.0))
                .into_any_element()
        } else {
            boxed(
                div()
                    .truncate()
                    .child(cx.t("agents.info.roleReviewer"))
                    .into_any_element(),
                cx,
            )
            .h(px(32.0))
            .flex()
            .items_center()
            .bg(colors.foreground.opacity(0.04))
            .text_color(colors.muted_foreground)
            .into_any_element()
        };
        div()
            .flex()
            .gap(px(10.0))
            .child(div().w(px(180.0)).flex_none().child(name))
            .child(div().flex_1().min_w_0().child(field(
                cx.t("agents.editor.role"),
                None,
                role,
                cx,
            )))
            .into_any_element()
    }

    /// The sheet: the form in a scroll, Cancelar and Salvar under it.
    fn sheet_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let coordinator = self.agent.preset.as_deref() == Some(GUIDE_PRESET);
        let cannot_save = !self.can_save(cx);
        let mut body = div().flex().flex_col().gap(px(16.0)).pb(px(4.0));
        if coordinator {
            body = body.child(
                div()
                    .debug_selector(|| "agent-sheet-locked".into())
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(10.0))
                    .bg(colors.foreground.opacity(0.05))
                    .text_size(px(12.0))
                    .text_color(colors.muted_foreground)
                    .child(cx.t("agents.sheet.coordinatorLocked")),
            );
        } else {
            body = body
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(16.0))
                        .child(AgentAvatarView::new(
                            "agent-editor-avatar",
                            &self.avatar,
                            None,
                            56.0,
                        ))
                        .child(div().flex_1().min_w_0().child(self.look_rows(cx))),
                )
                .child(self.identity(cx))
                .child(self.specialty(cx));
        }
        body = body.child(self.how_box(cx));
        if self.access_open {
            body = body.child(self.access_field(cx));
        }
        // A limit set before the sheet stays reachable, to drop it.
        if self.monthly_token_limit.is_some() {
            body = body.child(self.limit_field(cx));
        }
        body = body
            .child(self.instructions(cx))
            .children(self.more_box(cx));
        let cancel = cx.entity().downgrade();
        let saving = self.saving || self.deleting;
        let delete = self.delete_button(cx);
        let confirm_delete = self.delete_dialog(cx);
        div()
            .debug_selector(|| "agent-editor".into())
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(14.0))
            .child(
                div()
                    .debug_selector(|| "agent-editor-heading".into())
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .pr(px(28.0))
                    .when(coordinator, |head| {
                        head.child(AgentAvatarView::new(
                            "agent-editor-avatar",
                            &self.avatar,
                            None,
                            28.0,
                        ))
                    })
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.foreground)
                            .child(self.agent.name.clone()),
                    ),
            )
            .child(
                div()
                    .id("agent-sheet-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(footer(
                delete,
                [
                    Button::new("agent-editor-cancel")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Default)
                        .on_click(move |_, _, cx| {
                            let _ = cancel.update(cx, |_, cx| cx.emit(EditorEvent::Closed));
                        })
                        .child(cx.t("agents.editor.cancel"))
                        .into_any_element(),
                    Button::new("agent-editor-save")
                        .size(ButtonSize::Default)
                        .disabled(cannot_save || saving)
                        .on_click(cx.listener(|editor, _, _, cx| editor.save(cx)))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .when(saving, |label| {
                                    label.child(spinner("agent-editor-saving", 16.0))
                                })
                                .child(cx.t("agents.editor.save")),
                        )
                        .into_any_element(),
                ],
                cx,
            ))
            .children(confirm_delete)
            .into_any_element()
    }
}

/// Cancel and Save on the right; "Excluir agente" on the left when it shows.
fn footer(delete: Option<AnyElement>, actions: [AnyElement; 2], cx: &gpui::App) -> AnyElement {
    match delete {
        Some(delete) => dialog_footer_split(delete, actions, cx),
        None => dialog_footer(actions, cx),
    }
}
