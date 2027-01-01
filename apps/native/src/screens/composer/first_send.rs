//! A task's first prompt (`handleSubmitPrompt` with no session): starts its
//! conversation on the composer's provider and model, sends the turn, and
//! names an automatically named task after the prompt (`deriveTaskTitle`,
//! never a model).

use dcc_core::domain::task_title::derive_task_title;
use gpui::Context;

use super::launch::{Landed, Launch};
use super::{Busy, Composer, api};
use crate::data::desktop_api::TurnOptions;
use crate::i18n::Translate;

impl Composer {
    pub(super) fn first_send(
        &mut self,
        prompt: String,
        options: TurnOptions,
        from_field: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(start) = self.session.start.clone() else {
            return;
        };
        // No provider can start: the send button is off (`hasProvider`).
        let Some(pick) = self.new_task_pick() else {
            return;
        };
        let conversation = self.without_project();
        let untitled = if conversation {
            "newConversation.name"
        } else {
            "sidebar.newWorkspace"
        };
        let title = start
            .auto_named
            .then(|| derive_task_title(&prompt, &cx.t(untitled)));
        let thread_title = title.clone().or_else(|| start.name.clone());
        // The session starts on the pick: the turn needs no provider of its own.
        // A task from an issue: the agent reads the issue with this turn.
        let tool_instructions = dcc_core::domain::turn_instructions::merge_tool_instructions(
            options.tool_instructions.as_deref(),
            self.issue_going().map(|issue| issue.context.as_str()),
        );
        let options = TurnOptions {
            provider_id: None,
            model: None,
            tool_instructions,
            ..options
        };
        let endpoint = self.endpoint.clone();
        let failure = cx.t("native.sendFailed");
        let launch = Launch {
            key: self.session.draft_key(),
            busy: Busy::Sending,
            from_field,
            failure,
            work: Box::new(move |_| {
                let api = api(endpoint)?;
                // Before the session: the agent is bound to the folder it
                // starts in. Extra too: the message goes either way.
                if conversation
                    && let Err(error) = api.name_conversation_folder(&start.workspace_id, &prompt)
                {
                    eprintln!("[dcc-native] naming the conversation's folder failed: {error}");
                }
                let session = api.start_thread(
                    &start,
                    &pick.provider_id,
                    Some(&pick.model_id),
                    thread_title.as_deref(),
                )?;
                api.send_turn(&session, &prompt, None, &options)?;
                // Naming is extra: it never undoes an accepted first turn.
                if let Some(title) = &title
                    && let Err(error) = api.apply_task_title(&session, &start.workspace_id, title)
                {
                    eprintln!("[dcc-native] automatic task title failed: {error}");
                }
                Ok(Landed::Started)
            }),
        };
        self.launch(launch, cx);
    }
}
