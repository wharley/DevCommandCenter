//! "Sem projeto" in the quick composer: the first choice on any computer,
//! sent as a conversation in a folder of its own
//! (`docs/mockups/conversa-sem-projeto.html`, screen 4, local).

use gpui::{AnyElement, App, Context, IntoElement, SharedString, Window, px};

use super::{DRAFT, QuickComposer};
use crate::data::conversation::ThreadStart;
use crate::data::quick_composer::Launch;
use crate::data::tasks::Project;
use crate::i18n::Translate;
use crate::project::{ProjectGlyph, conversation_tile};
use crate::screens::composer::ComposerSession;

/// What the field points at: no files to mention, no project's model.
pub(super) fn session() -> ComposerSession {
    ComposerSession {
        start: Some(ThreadStart {
            workspace_id: DRAFT.into(),
            project_id: String::new(),
            additional_workspace_ids: Vec::new(),
            name: None,
            auto_named: true,
        }),
        ..ComposerSession::default()
    }
}

/// The project's mascot and name; the balloon and "Sem projeto" without one.
pub(super) fn face(
    project: Option<&Project>,
    side: f32,
    radius: f32,
    cx: &App,
) -> (AnyElement, SharedString) {
    match project {
        None => (conversation_tile(side, cx), cx.t("noProject.label")),
        Some(project) => (
            ProjectGlyph::new(
                project.icon.as_deref(),
                project.color.as_deref(),
                Some(project.root_path.as_str()),
            )
            .tile(side)
            .radius(px(radius))
            .into_any_element(),
            project.display_name.clone().into(),
        ),
    }
}

impl QuickComposer {
    pub fn pick_without_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() {
            return;
        }
        self.selection.without_project = true;
        self.only_conversation = false;
        self.picked(window, cx);
    }

    /// The row ⏎ takes before any is chosen: a list just read never offers
    /// "Sem projeto" to who was on a project.
    pub(super) fn first_row(&self) -> usize {
        usize::from(!self.selection.without_project)
    }

    /// A conversation known not to have started.
    pub(super) fn not_started(launch: &Launch) -> bool {
        launch.request.without_project && launch.phase == "failed" && launch.workspace_id.is_none()
    }

    /// Going elsewhere: what failed in the last place is said no more.
    pub(super) fn leave_not_started(&mut self) {
        if let Some(launch) = self
            .launch
            .as_ref()
            .filter(|launch| Self::not_started(launch))
        {
            self.reviewed = Some(launch.id.clone());
        }
    }

    /// "Tentar de novo": the conversation that did not start, once more with
    /// what the field holds.
    pub(super) fn start_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recover(cx);
        let held = self.held(cx);
        self.composer.update(cx, |composer, cx| {
            // The last frame still held it.
            composer.quick_held = held;
            composer.send(window, cx)
        });
    }
}
