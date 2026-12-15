//! "Quer montar a equipe dele?": when a project joins DCC, the Coordinator's
//! conversation shows the team its folders suggest (Synara's project scan,
//! `dcc_core::domain::agent_suggestions`): a row per agent with its folders
//! and "Criar…" (the editor, filled), "Criar os N" and "Agora não". Read
//! from the folders, no model; nothing is made before a click. "Agora não"
//! closes the card for good; a team made from it answers it only while it
//! is there (`team_made`, Synara #2674).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use dcc_core::domain::agent::ResidentAgentDraft;
use dcc_core::domain::agent_conversation::home_agent_id;
use dcc_core::domain::agent_guide::GUIDE_PRESET;
use dcc_core::domain::agent_suggestions::{
    ProjectFolders, SuggestedAgent, free_name, suggest_agents, suggested_draft,
};
use dcc_core::domain::consult::is_consult_root;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::room::{RoomEvent, TeamRoom};
use crate::agent::AgentAvatarView;
use crate::data::agent_proposals::new_record;
use crate::data::agents::AgentRecord;
use crate::data::team_arrival::{TeamArrival, scan_folders};
use crate::data::team_made::MadeState;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Toaster};

/// One agent on the card.
#[derive(Clone, Debug)]
pub(crate) struct SuggestionRow {
    /// The template's own name ("Frontend"), to know it once made.
    base: String,
    folders: Vec<String>,
    draft: ResidentAgentDraft,
}

/// The card of one project.
#[derive(Clone, Debug)]
pub(crate) struct Suggestion {
    project_id: String,
    project_name: String,
    folders: Vec<String>,
    rows: Vec<SuggestionRow>,
}

#[derive(Default)]
pub(crate) struct TeamSuggestions {
    pub(crate) arrival: TeamArrival,
    /// By project: what its folders suggest (`None`: nothing).
    scanned: HashMap<String, Option<Suggestion>>,
    scanning: HashSet<String>,
    making: bool,
}

impl TeamSuggestions {
    pub(crate) fn load(path: Option<PathBuf>) -> Self {
        Self {
            arrival: TeamArrival::load(path.as_deref()),
            ..Default::default()
        }
    }
}

/// `a`, `a e b`, `a, b e c`.
fn listed(items: &[String], and: &str) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{}{and}{last}", rest.join(", ")),
    }
}

impl TeamRoom {
    /// The rows still to make: one made (by its name, or its template's
    /// name in this project) leaves the card.
    fn open_rows(suggestion: &Suggestion, agents: &[AgentRecord]) -> Vec<SuggestionRow> {
        suggestion
            .rows
            .iter()
            .filter(|row| {
                !agents.iter().any(|agent| {
                    agent.name.eq_ignore_ascii_case(&row.draft.name)
                        || (agent.projects.contains(&suggestion.project_id)
                            && agent
                                .name
                                .to_lowercase()
                                .starts_with(&row.base.to_lowercase()))
                })
            })
            .cloned()
            .collect()
    }

    /// The suggestion of `project`, named in the person's language.
    fn suggestion_of(
        &self,
        (project_id, project_name): (&str, &str),
        folders: &ProjectFolders,
        agents: &[AgentRecord],
        cx: &gpui::App,
    ) -> Option<Suggestion> {
        let suggested: Vec<SuggestedAgent> = suggest_agents(folders);
        let taken: Vec<String> = agents.iter().map(|agent| agent.name.clone()).collect();
        let rows: Vec<SuggestionRow> = suggested
            .iter()
            .filter_map(|suggestion| {
                let id = suggestion.template;
                let base = cx.t(&format!("agents.templates.{id}.name")).to_string();
                let name = free_name(&base, project_name, &taken)?;
                let draft = suggested_draft(
                    suggestion,
                    &name,
                    &cx.t(&format!("agents.templates.{id}.does")),
                    project_id,
                )?;
                Some(SuggestionRow {
                    base,
                    folders: suggestion.folders.clone(),
                    draft,
                })
            })
            .collect();
        (!rows.is_empty()).then(|| Suggestion {
            project_id: project_id.to_string(),
            project_name: project_name.to_string(),
            folders: suggested
                .iter()
                .flat_map(|agent| agent.folders.clone())
                .collect(),
            rows,
        })
    }

    /// Reads the folders of each project new to the team, once.
    fn scan_new_projects(&mut self, agents: &[AgentRecord], cx: &mut Context<Self>) {
        // Agents and projects come in the same read, the Coordinator always
        // among them: before it, nothing is read yet and every project
        // would look new.
        if !agents
            .iter()
            .any(|agent| agent.preset.as_deref() == Some(GUIDE_PRESET))
        {
            return;
        }
        let projects: Vec<(String, String, String)> = {
            let mut seen = HashSet::new();
            self.sidebar
                .read(cx)
                .projects()
                .iter()
                // An agent's own conversation and a repository only
                // consulted are not projects of the person's.
                .filter(|project| !project.missing && home_agent_id(&project.project_id).is_none())
                .filter(|project| {
                    !dirs::home_dir().is_some_and(|home| {
                        is_consult_root(&home, std::path::Path::new(&project.root_path))
                    })
                })
                .filter(|project| seen.insert(project.project_id.clone()))
                .map(|project| {
                    (
                        project.project_id.clone(),
                        project.display_name.clone(),
                        project.root_path.clone(),
                    )
                })
                .collect()
        };
        let ids: Vec<String> = projects.iter().map(|(id, _, _)| id.clone()).collect();
        let new = self.suggestions.arrival.new_projects(&ids);
        let team: Vec<String> = agents.iter().map(|agent| agent.id.clone()).collect();
        for (id, name, root) in projects {
            // A team made from the card answers it while it is there; one
            // of them deleted, the project is asked again (Synara #2674).
            match self.suggestions.arrival.made_state(&id, &team) {
                Some(MadeState::Here) => continue,
                Some(MadeState::Gone) => {
                    self.suggestions.arrival.forget_made(&id);
                    self.suggestions.scanned.remove(&id);
                }
                None => {}
            }
            if !new.contains(&id)
                || self.suggestions.scanned.contains_key(&id)
                || !self.suggestions.scanning.insert(id.clone())
            {
                continue;
            }
            let agents = agents.to_vec();
            cx.spawn(async move |room, cx| {
                let folders = cx
                    .background_executor()
                    .spawn(async move { scan_folders(std::path::Path::new(&root)) })
                    .await;
                let _ = room.update(cx, |room, cx| {
                    let suggestion = room.suggestion_of((&id, &name), &folders, &agents, cx);
                    room.suggestions.scanning.remove(&id);
                    if suggestion.is_none() {
                        // Nothing to suggest: never looked at again.
                        room.suggestions.arrival.mark_project(&id);
                    }
                    room.suggestions.scanned.insert(id, suggestion);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// "Agora não" (for good), or its team made (`made`: while it is there).
    fn close_suggestion(
        &mut self,
        project_id: &str,
        made: Option<Vec<String>>,
        cx: &mut Context<Self>,
    ) {
        match made {
            Some(ids) => self.suggestions.arrival.mark_made(project_id, ids),
            None => self.suggestions.arrival.mark_project(project_id),
        }
        self.suggestions
            .scanned
            .insert(project_id.to_string(), None);
        cx.notify();
    }

    /// "Criar os N": every row still open.
    fn make_suggested(
        &mut self,
        project_id: String,
        drafts: Vec<ResidentAgentDraft>,
        cx: &mut Context<Self>,
    ) {
        let Some(api) = self.api.clone() else {
            Toaster::error(cx.t("native.desktopClosed"), cx);
            return;
        };
        self.suggestions.making = true;
        cx.notify();
        cx.spawn(async move |room, cx| {
            let made = cx
                .background_executor()
                .spawn(async move {
                    let mut ids = Vec::new();
                    for draft in &drafts {
                        let body = serde_json::to_value(draft).map_err(|error| {
                            crate::data::desktop_api::ApiError::Failed(error.to_string())
                        })?;
                        ids.push(api.create_agent(&body)?);
                    }
                    Ok::<_, crate::data::desktop_api::ApiError>(ids)
                })
                .await;
            let _ = room.update(cx, |room, cx| {
                room.suggestions.making = false;
                match made {
                    Ok(ids) => {
                        room.close_suggestion(&project_id, Some(ids), cx);
                        if !cfg!(test) {
                            room.sidebar
                                .update(cx, |sidebar, cx| sidebar.reload_now(cx));
                        }
                    }
                    Err(error) => Toaster::error(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The card, in the Coordinator's conversation only.
    pub(super) fn suggestion_card(
        &mut self,
        agents: &[AgentRecord],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.focus.is_some() {
            return None;
        }
        self.scan_new_projects(agents, cx);
        let (suggestion, rows) = self
            .suggestions
            .scanned
            .values()
            .flatten()
            .map(|suggestion| (suggestion.clone(), Self::open_rows(suggestion, agents)))
            .find(|(_, rows)| !rows.is_empty())?;
        let coordinator = agents
            .iter()
            .find(|agent| agent.preset.as_deref() == Some(GUIDE_PRESET))?;
        let colors = cx.theme().colors.clone();
        let and = cx.t("agents.suggest.and");
        let lines: Vec<AnyElement> = rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                let record = new_record(row.draft.clone());
                div()
                    .debug_selector(move || format!("room-suggest-row-{index}"))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(12.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(colors.border)
                    .child(AgentAvatarView::new(
                        SharedString::from(format!("room-suggest-face-{index}")),
                        &row.draft.avatar,
                        None,
                        24.0,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.0))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(colors.foreground)
                                            .child(row.draft.name.clone()),
                                    )
                                    .child(div().text_color(colors.muted_foreground).child(
                                        format!(
                                            "· {}",
                                            row.folders
                                                .iter()
                                                .map(|folder| format!("{folder}/**"))
                                                .collect::<Vec<_>>()
                                                .join(", ")
                                        ),
                                    )),
                            ),
                    )
                    .child(
                        Button::new(SharedString::from(format!("room-suggest-edit-{index}")))
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(RoomEvent::EditDraft(record.clone()))
                            }))
                            .child(cx.t("agents.suggest.create")),
                    )
                    .into_any_element()
            })
            .collect();
        let project_id = suggestion.project_id.clone();
        let drafts: Vec<ResidentAgentDraft> = rows.iter().map(|row| row.draft.clone()).collect();
        let count = drafts.len() as i64;
        let all = (count > 1).then(|| {
            let project_id = project_id.clone();
            Button::new("room-suggest-all")
                .size(ButtonSize::Sm)
                .disabled(self.suggestions.making)
                .on_click(cx.listener(move |room, _, _, cx| {
                    room.make_suggested(project_id.clone(), drafts.clone(), cx)
                }))
                .child(cx.t_with("agents.newAgent.createTeam", &Args::count(count)))
        });
        let not_now = Button::new("room-suggest-not-now")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .on_click(
                cx.listener(move |room, _, _, cx| room.close_suggestion(&project_id, None, cx)),
            )
            .child(cx.t("agents.suggest.notNow"));
        let folders: Vec<String> = suggestion.folders.clone();
        Some(
            div()
                .debug_selector(|| "room-suggest".into())
                .flex()
                .items_start()
                .gap(px(10.0))
                .child(AgentAvatarView::new(
                    "room-suggest-by",
                    &coordinator.avatar,
                    None,
                    32.0,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(colors.foreground)
                                        .child(coordinator.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(colors.muted_foreground)
                                        .child(cx.t("agents.suggest.now")),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(13.5))
                                .line_height(px(21.0))
                                .text_color(colors.foreground)
                                .child(
                                    cx.t_with(
                                        "agents.suggest.intro",
                                        &Args::default()
                                            .with("project", suggestion.project_name.clone())
                                            .with("folders", listed(&folders, &and)),
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .mt(px(6.0))
                                .rounded(px(12.0))
                                .border_1()
                                .border_color(colors.border)
                                .bg(colors.card)
                                .overflow_hidden()
                                .children(lines)
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .px(px(12.0))
                                        .py(px(8.0))
                                        .children(all)
                                        .child(not_now),
                                ),
                        )
                        .child(
                            div()
                                .mt(px(2.0))
                                .text_size(px(11.5))
                                .text_color(colors.muted_foreground)
                                .child(cx.t("agents.suggest.note")),
                        ),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext, Modifiers, TestAppContext, WindowAppearance};

    use super::super::AgentPage;
    use super::super::room_tests::agent;
    use super::listed;
    use crate::data::loader::SidebarData;
    use crate::data::tasks::Project;
    use crate::screens::composer::Composer;
    use crate::screens::sidebar::Sidebar;
    use crate::theme::{Theme, ThemePreference};

    fn project(root: &std::path::Path, id: &str) -> Project {
        let root = root.to_string_lossy().to_string();
        Project {
            id: root.clone(),
            root_path: root,
            display_name: id.into(),
            icon: None,
            color: None,
            pinned_at: None,
            project_id: id.into(),
            name: id.into(),
            base_branch: "main".into(),
            missing: false,
        }
    }

    #[gpui::test]
    fn a_new_project_gets_the_team_its_folders_suggest(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
            crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
            crate::ui::text_input::bind_keys(cx);
        });
        let dir = tempfile::tempdir().unwrap();
        let seen = dir.path().join("seen.json");
        let old = dir.path().join("old");
        let shop = dir.path().join("shop");
        for folder in [
            "old/web",
            "shop/apps/web",
            "shop/api",
            "shop/.github/workflows",
        ] {
            std::fs::create_dir_all(dir.path().join(folder)).unwrap();
        }
        let (port, desktop) = crate::test_support::fake_desktop_answers(vec![
            (200, r#"{"agent":{"id":"a-1"}}"#.into()),
            (200, r#"{"agent":{"id":"a-2"}}"#.into()),
        ]);
        let (page, cx) = cx.add_window_view(move |window, cx| {
            let sidebar = cx.new(|cx| Sidebar::new(false, false, false, seen, cx));
            let composer = cx.new(|cx| Composer::new(window, cx));
            AgentPage::new("guide".into(), sidebar, composer, cx)
        });
        cx.simulate_resize(gpui::size(gpui::px(1200.0), gpui::px(1400.0)));
        let team = || {
            let mut backend = agent("a-0", "Backend", "", Vec::new());
            backend.preset = None;
            vec![
                agent(
                    "guide",
                    "Coordenador",
                    dcc_core::domain::agent_guide::GUIDE_PRESET,
                    Vec::new(),
                ),
                backend,
            ]
        };
        let apply =
            |page: &mut AgentPage, projects: Vec<Project>, cx: &mut gpui::Context<AgentPage>| {
                page.sidebar.update(cx, |sidebar, cx| {
                    sidebar.apply_for_tests(
                        SidebarData {
                            agents: team(),
                            projects,
                            ..SidebarData::default()
                        },
                        cx,
                    )
                });
            };
        // The projects there first never get the card.
        let first = vec![project(&old, "old")];
        page.update(cx, |page, cx| {
            apply(page, first.clone(), cx);
            page.open_room(None, cx);
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("room-suggest").is_none());
        // A new one does: Frontend and CI, and Backend under its project's
        // name, the team has a Backend already.
        page.update(cx, |page, cx| {
            apply(page, vec![project(&old, "old"), project(&shop, "shop")], cx)
        });
        cx.run_until_parked();
        cx.run_until_parked();
        assert!(cx.debug_bounds("room-suggest").is_some());
        let room = page.read_with(cx, |page, _| page.room.as_ref().unwrap().0.clone());
        let names = room.read_with(cx, |room, _| {
            let suggestion = room.suggestions.scanned["shop"].clone().unwrap();
            suggestion
                .rows
                .iter()
                .map(|row| row.draft.name.clone())
                .collect::<Vec<_>>()
        });
        assert_eq!(names, ["Frontend", "Backend · shop", "CI"]);
        assert!(cx.debug_bounds("room-suggest-row-2").is_some());
        room.update(cx, |room, _| {
            room.api = Some(crate::data::desktop_api::DesktopApi::new(port, "k"));
            // Two answers: the third row is made by hand first.
            room.suggestions
                .scanned
                .get_mut("shop")
                .unwrap()
                .as_mut()
                .unwrap()
                .rows
                .pop();
        });
        cx.run_until_parked();
        let all = cx.debug_bounds("room-suggest-all").unwrap();
        cx.simulate_click(all.center(), Modifiers::none());
        cx.run_until_parked();
        assert!(
            crate::test_support::desktop_done(&desktop, || cx.run_until_parked()),
            "the desktop never got both agents"
        );
        let made = desktop.join().unwrap();
        let body: serde_json::Value = serde_json::from_str(&made[0].1).unwrap();
        assert_eq!(body["name"], "Frontend");
        assert_eq!(body["role"], "Cuida de telas, componentes e CSS");
        assert_eq!(body["projects"], serde_json::json!(["shop"]));
        // Its folders are its own, not a line in its instructions.
        assert_eq!(body["paths"], serde_json::json!(["apps/web/**"]));
        assert!(
            !body["extraInstructions"]
                .as_str()
                .unwrap()
                .contains("apps/web")
        );
        // Made: the card goes while the team it made is there.
        cx.run_until_parked();
        assert!(cx.debug_bounds("room-suggest").is_none());
        room.read_with(cx, |room, _| {
            assert_eq!(
                room.suggestions
                    .arrival
                    .made_state("shop", &["a-1".into(), "a-2".into()]),
                Some(crate::data::team_made::MadeState::Here)
            );
        });
        // Those agents deleted (the team here never had them once the list
        // caught up): the same project is asked again, with what is missing
        // (Synara #2674).
        room.update(cx, |room, cx| {
            room.suggestions.arrival.age_made(10);
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.refresh());
        cx.run_until_parked();
        assert!(cx.debug_bounds("room-suggest").is_some());
        assert!(cx.debug_bounds("room-suggest-all").is_some());
        // "Agora não" closes it for good.
        let later = cx.debug_bounds("room-suggest-not-now").unwrap();
        cx.simulate_click(later.center(), Modifiers::none());
        cx.run_until_parked();
        assert!(cx.debug_bounds("room-suggest").is_none());
        room.read_with(cx, |room, _| {
            let mut arrival = room.suggestions.arrival.clone();
            assert!(arrival.new_projects(&["shop".to_string()]).is_empty());
        });
    }

    #[test]
    fn folders_read_as_a_sentence() {
        let list = |items: &[&str]| {
            items
                .iter()
                .map(|item| item.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(listed(&list(&["api"]), " e "), "api");
        assert_eq!(
            listed(&list(&["apps/web", "api", "ci"]), " e "),
            "apps/web, api e ci"
        );
    }
}
