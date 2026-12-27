//! "Onde mora" on "Novo agente": the computer the agent will live on, one
//! card each. What the form picks from — projects, teammates, models,
//! accounts, skills, connectors — is that computer's, so picking another
//! one changes them all; what was picked for the first is kept for coming
//! back. An agent that exists stays where it is, and its sheet offers its
//! own computer's.

use std::collections::HashMap;

use dcc_core::domain::agent_access::AccessLevel;
use dcc_core::domain::agent_guide::GUIDE_PRESET;
use dcc_core::domain::agent_suggestions::ProjectFolders;
use dcc_core::domain::provider::{ProviderAccount, ProviderDescriptor};
use gpui::{AnyElement, App, Context, SharedString, div, prelude::*, px};
use serde::Deserialize;

use super::AgentPage;
use super::editor::{AgentEditor, label};
use super::editor_chain::{Teammate, callable};
use super::editor_projects::project_options;
use super::team_computers::{here, machine_args};
use crate::data::desktop_api::{ApiError, DesktopApi};
use crate::data::machine_agents::{AgentState as CliState, agent_state};
use crate::data::machine_lists::Reach;
use crate::data::machine_team::MachineTeam;
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::{Icon, Toaster};

/// Whether an agent can be made on a computer now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Ready {
    #[default]
    Yes,
    Connecting,
    Away,
    /// Its DCC does not take agents made from here yet.
    Old,
}

/// A computer the agent may live on, and what the form starts from there.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Computer {
    /// None: this one.
    pub machine: Option<String>,
    pub name: String,
    pub ready: Ready,
    /// Its projects, by its own ids.
    pub projects: Vec<(String, String)>,
    pub teammates: Vec<Teammate>,
    /// What a new agent there runs on until another is picked.
    pub engine: (Option<String>, Option<String>),
}

/// What the form holds of one computer.
#[derive(Clone, Default)]
pub(crate) struct Kit {
    pub projects: Vec<(String, String)>,
    pub teammates: Vec<Teammate>,
    pub catalog: Vec<ProviderDescriptor>,
    pub accounts: Vec<ProviderAccount>,
    pub connectors: Vec<(String, String)>,
    pub skills: Vec<(String, String)>,
    pub folders: Vec<(String, ProjectFolders)>,
    /// Whether the catalog is that computer's own.
    pub read: bool,
    pub picked: Picked,
}

/// What the person picked among them.
#[derive(Clone, Default)]
pub(crate) struct Picked {
    pub projects: Vec<String>,
    pub projects_chosen: bool,
    pub skills: Vec<String>,
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub account_id: Option<String>,
    pub connectors: std::collections::BTreeMap<String, AccessLevel>,
}

/// Where the form's agent lives, and where it may.
#[derive(Default)]
pub(crate) struct Home {
    pub machine: Option<String>,
    pub computers: Vec<Computer>,
    /// The other computers' forms, as they were left.
    pub kept: HashMap<Option<String>, Kit>,
    /// Whether the catalog held is this computer's (`Kit::read`).
    pub read: bool,
}

/// A project of `/api/v1/agents/form`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FormProject {
    project_id: String,
    folders: ProjectFolders,
    skills: Vec<(String, String)>,
}

struct FormRead {
    catalog: Vec<ProviderDescriptor>,
    accounts: Vec<ProviderAccount>,
    projects: Vec<FormProject>,
}

impl DesktopApi {
    /// What the form picks from on this API's computer.
    fn agent_form(&self) -> Result<FormRead, ApiError> {
        // The three are the machine's own reads; none waits on another.
        let (catalog, accounts, projects) = std::thread::scope(|reads| {
            let catalog = reads.spawn(|| self.machine_providers());
            let accounts = reads.spawn(|| self.provider_account_list());
            // This computer's were read when the form opened.
            let projects = match self.machine() {
                Some(_) => self.get("/api/v1/agents/form"),
                None => Ok(serde_json::json!({ "projects": [] })),
            };
            let gone = |_| Err(ApiError::Failed("the read stopped".to_string()));
            (
                catalog.join().unwrap_or_else(gone),
                accounts.join().unwrap_or_else(|_| Ok(Vec::new())),
                projects,
            )
        });
        let projects = projects?;
        Ok(FormRead {
            catalog: catalog?,
            accounts: accounts?,
            projects: serde_json::from_value(projects["projects"].clone())
                .map_err(|error| ApiError::Failed(error.to_string()))?,
        })
    }
}

impl Computer {
    pub(super) fn of(team: &MachineTeam) -> Self {
        let agents = team.agents.as_deref().unwrap_or_default();
        // As its Coordinator runs: a login that works there.
        let engine = agents
            .iter()
            .find(|agent| agent.preset.as_deref() == Some(GUIDE_PRESET))
            .map(|agent| (agent.provider_id.clone(), agent.model.clone()))
            .unwrap_or_default();
        Self {
            machine: Some(team.machine.clone()),
            name: team.name.clone(),
            ready: match team.reach {
                Reach::Away => Ready::Away,
                Reach::Connecting => Ready::Connecting,
                Reach::Online if team.care.is_none() => Ready::Old,
                Reach::Online => Ready::Yes,
            },
            projects: team.projects.clone(),
            teammates: callable(agents, ""),
            engine,
        }
    }

    /// The form there before anything is picked. `names`: a catalog to name
    /// its models by until its own is read.
    pub(super) fn blank_kit(&self, names: &[ProviderDescriptor]) -> Kit {
        Kit {
            projects: self.projects.clone(),
            teammates: self.teammates.clone(),
            catalog: names.to_vec(),
            picked: Picked {
                provider_id: self.engine.0.clone(),
                model: self.engine.1.clone(),
                ..Picked::default()
            },
            ..Kit::default()
        }
    }
}

impl AgentPage {
    /// The computers an agent may live on: this one and the paired machines.
    pub(super) fn computers(&self, cx: &App) -> Vec<Computer> {
        let sidebar = self.sidebar.read(cx);
        let session = &self.composer.read(cx).session;
        let this = Computer {
            machine: None,
            name: here(cx).to_string(),
            ready: Ready::Yes,
            projects: project_options(sidebar.projects()),
            teammates: callable(sidebar.agents(), ""),
            engine: (session.provider_id.clone(), session.model.clone()),
        };
        std::iter::once(this)
            .chain(sidebar.machine_teams().iter().map(Computer::of))
            .collect()
    }

    /// "Novo agente" open while a machine comes back or goes away.
    pub(super) fn follow_new_agent(&mut self, cx: &mut Context<Self>) {
        let Some((editor, _)) = &self.editor else {
            return;
        };
        if !editor.read(cx).is_new() {
            return;
        }
        let (editor, computers) = (editor.clone(), self.computers(cx));
        editor.update(cx, |editor, cx| {
            if editor.home.computers != computers {
                editor.home.computers = computers;
                cx.notify();
            }
        });
    }
}

impl AgentEditor {
    /// The computers "Onde mora" offers, and this one's form for when it is
    /// picked while the agent starts on a machine.
    pub(crate) fn with_computers(mut self, computers: Vec<Computer>, here: Option<Kit>) -> Self {
        self.home.computers = computers;
        if let Some(here) = here {
            self.home.kept.insert(None, here);
        }
        self
    }

    /// "Novo agente" opened on `machine`.
    pub(super) fn starts_on(&mut self, machine: Option<String>, cx: &mut Context<Self>) {
        if let Some(id) = &machine {
            self.api = self.api.as_ref().map(|api| api.on_machine(id));
            self.accounts.clear();
            self.connector_names.clear();
            self.home.machine = machine;
            self.load_connectors(cx);
        }
    }

    /// The machine the agent lives on, by its name; none for this computer.
    pub(super) fn home_name(&self) -> Option<&str> {
        let machine = self.home.machine.as_ref()?;
        self.home
            .computers
            .iter()
            .find(|computer| computer.machine.as_ref() == Some(machine))
            .map(|computer| computer.name.as_str())
    }

    /// Everything of the computer shown leaves for `next`'s.
    fn swap_kit(&mut self, next: Kit) -> Kit {
        use std::mem::replace;
        let picked = next.picked;
        Kit {
            projects: replace(&mut self.project_options, next.projects),
            teammates: replace(&mut self.teammates, next.teammates),
            catalog: replace(&mut self.catalog, next.catalog),
            accounts: replace(&mut self.accounts, next.accounts),
            connectors: replace(&mut self.connector_names, next.connectors),
            skills: replace(&mut self.skill_options, next.skills),
            folders: replace(&mut self.project_folders, next.folders),
            read: replace(&mut self.home.read, next.read),
            picked: Picked {
                projects: replace(&mut self.projects, picked.projects),
                projects_chosen: replace(&mut self.projects_chosen, picked.projects_chosen),
                skills: replace(&mut self.skills, picked.skills),
                provider_id: replace(&mut self.provider_id, picked.provider_id),
                model: replace(&mut self.model, picked.model),
                effort: replace(&mut self.effort, picked.effort),
                account_id: replace(&mut self.account_id, picked.account_id),
                connectors: replace(&mut self.tool_access.connectors, picked.connectors),
            },
        }
    }

    /// A card of "Onde mora" clicked.
    pub(crate) fn live_on(&mut self, machine: Option<String>, cx: &mut Context<Self>) {
        if self.home.machine == machine || self.saving {
            return;
        }
        let Some(computer) = self
            .home
            .computers
            .iter()
            .find(|computer| computer.machine == machine && computer.ready == Ready::Yes)
            .cloned()
        else {
            return;
        };
        let next = self
            .home
            .kept
            .remove(&machine)
            .unwrap_or_else(|| computer.blank_kit(&self.catalog));
        let left = self.swap_kit(next);
        let from = std::mem::replace(&mut self.home.machine, machine);
        self.home.kept.insert(from, left);
        self.api = self.api.as_ref().map(|api| match &self.home.machine {
            Some(machine) => api.on_machine(machine),
            None => api.of_this_computer(),
        });
        self.tab_account = None;
        // Everyone "Time de código" makes is there already.
        if self.team && self.team_missing(cx).is_empty() {
            self.team = false;
        }
        self.fill_paths(cx);
        if self.connector_names.is_empty() {
            self.load_connectors(cx);
        }
        self.read_home(cx);
        cx.notify();
    }

    /// Reads the catalog, accounts, skills and folders of the agent's
    /// computer, once.
    pub(super) fn read_home(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.api.clone().filter(|_| !self.home.read) else {
            return;
        };
        let asked = self.home.machine.clone();
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { api.agent_form() })
                .await;
            let _ = this.update(cx, |editor, cx| {
                // Another computer was picked while this one was read.
                if editor.home.machine != asked {
                    return;
                }
                match read {
                    Ok(read) => editor.fill_home(read, cx),
                    Err(error) => Toaster::error(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn fill_home(&mut self, read: FormRead, cx: &mut Context<Self>) {
        self.home.read = true;
        self.catalog = read.catalog;
        self.accounts = read.accounts;
        // Never one that exists: what it runs on is the person's to change.
        if self.is_new()
            && self.provider_id.is_none()
            && let Some(provider) = self
                .catalog
                .iter()
                .find(|provider| agent_state(provider) == CliState::Ready)
        {
            self.model = provider.models.first().map(|model| model.id.clone());
            self.provider_id = Some(provider.id.0.clone());
        }
        // "Roda em" opened before its models were here.
        if self.picker.open {
            self.picker.tab = crate::data::model_picker::initial_tab(
                &self.catalog,
                &self.favorites,
                self.provider_id.as_deref(),
            );
        }
        // This computer's skills and folders were read when the form opened.
        if self.home.machine.is_none() {
            return;
        }
        let mut skills: Vec<(String, String)> = Vec::new();
        let mut folders: Vec<(String, ProjectFolders)> = Vec::new();
        for project in read.projects {
            // An agent that exists picks among its projects' skills.
            let works_there = self.is_new()
                || self.projects.is_empty()
                || self.projects.contains(&project.project_id);
            for skill in project.skills.into_iter().filter(|_| works_there) {
                if !skills.iter().any(|(name, _)| *name == skill.0) {
                    skills.push(skill);
                }
            }
            if !folders.iter().any(|(id, _)| *id == project.project_id) {
                folders.push((project.project_id, project.folders));
            }
        }
        skills.sort_by(|a, b| a.0.cmp(&b.0));
        self.set_skill_options(skills);
        self.project_folders = folders;
        self.fill_paths(cx);
    }

    /// A quiet word beside a row's name: whose projects, whose accounts.
    pub(super) fn beside(&self, name: SharedString, key: &str, cx: &App) -> AnyElement {
        let note = self
            .home_name()
            .map(|machine| cx.t_with(key, &machine_args(machine)));
        div()
            .flex()
            .items_baseline()
            .gap(px(5.0))
            .child(div().flex_none().child(name))
            .children(note.map(|note| {
                div()
                    .debug_selector(|| "agent-sheet-computer".into())
                    .max_w(px(200.0))
                    .truncate()
                    .text_size(px(11.0))
                    .text_color(cx.theme().colors.muted_foreground)
                    .child(note)
            }))
            .into_any_element()
    }

    /// "Onde mora": a card per computer; none while no machine is paired.
    pub(super) fn place_field(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.home.computers.len() < 2 {
            return None;
        }
        let colors = cx.theme().colors.clone();
        let mac = cfg!(target_os = "macos");
        let cards: Vec<AnyElement> = self
            .home
            .computers
            .iter()
            .enumerate()
            .map(|(index, computer)| {
                let on = computer.machine == self.home.machine;
                let ready = computer.ready == Ready::Yes;
                let line = cx.t(match (&computer.machine, computer.ready) {
                    (None, _) if mac => "agents.computers.needsHere",
                    (None, _) => "agents.computers.needsHereOther",
                    (_, Ready::Away) => "agents.computers.away",
                    (_, Ready::Connecting) => "agents.computers.connecting",
                    (_, Ready::Old) => "agents.computers.needsUpdate",
                    (_, Ready::Yes) if mac => "agents.computers.goesOn",
                    (_, Ready::Yes) => "agents.computers.goesOnOther",
                });
                let icon = match computer.machine {
                    Some(_) => "server",
                    None => "monitor",
                };
                let machine = computer.machine.clone();
                let hover = colors.foreground.opacity(0.35);
                div()
                    .id(SharedString::from(format!("agent-place-{index}")))
                    .debug_selector(move || format!("agent-place-{index}"))
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .rounded(px(10.0))
                    // The picked one's edge is thicker, its text in place.
                    .map(|card| {
                        if on {
                            card.border_2()
                                .border_color(colors.foreground)
                                .bg(colors.accent)
                                .px(px(9.0))
                                .py(px(7.0))
                        } else {
                            card.border_1()
                                .border_color(colors.border)
                                .bg(colors.background)
                                .px(px(10.0))
                                .py(px(8.0))
                        }
                    })
                    .when(!ready, |card| card.opacity(0.5).border_dashed())
                    .when(ready && !on, |card| {
                        card.cursor_pointer()
                            .hover(move |card| card.border_color(hover))
                            .on_click(cx.listener(move |editor, _, _, cx| {
                                editor.live_on(machine.clone(), cx)
                            }))
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .min_w_0()
                            .text_size(px(12.5))
                            .text_color(colors.foreground)
                            .child(div().flex_none().child(Icon::new(icon).size(13.0)))
                            .child(div().min_w_0().truncate().child(computer.name.clone())),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.0))
                            .text_color(colors.muted_foreground)
                            .child(line),
                    )
                    .into_any_element()
            })
            .collect();
        let columns = cards.len().min(3) as u16;
        Some(
            div()
                .debug_selector(|| "agent-place".into())
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(label(cx.t("agents.computers.livesOn"), cx))
                .child(div().grid().grid_cols(columns).gap(px(6.0)).children(cards))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
#[path = "editor_place_tests.rs"]
mod tests;
