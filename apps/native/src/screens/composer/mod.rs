//! Screen 3: the composer (`WorkspaceComposer`) under the conversation. The
//! prompt goes to the desktop, which runs the agent (`data::desktop_api`):
//! Enter sends, the stop button interrupts, and a draft is kept per
//! conversation while you move between tasks. Files go in as chips: the +
//! menu, a pasted image, a drop, or `@arquivo`.

mod access_sync;
mod account_usage;
mod accounts;
mod agent_rows;
#[cfg(test)]
mod agent_rows_tests;
mod annotate;
mod annotation;
mod appshots;
mod attachments;
mod cli_models;
mod context_rail;
mod controls;
mod deps_chip;
mod drafts;
mod first_send;
mod float_surface;
mod handoff;
mod images;
mod issue_strip;
mod launch;
mod limit_accounts;
mod local_branch;
mod machine_away;
pub(crate) mod machine_scope;
pub(crate) mod mentions;
mod no_project;
mod objective;
pub(crate) mod picker;
pub(crate) mod picker_composer;
pub(crate) mod picker_host;
mod popups;
pub(crate) mod prompt;
mod queue;
mod quick_surface;
pub(crate) mod reply;
mod settings;
mod side_question;
mod slash;
pub(crate) use settings::load_settings;
#[cfg(test)]
mod draft_windows_tests;
#[cfg(test)]
mod list_tests;
#[cfg(test)]
mod slash_tests;
mod strips;
mod surface;
mod uploads;
#[cfg(test)]
mod uploads_tests;
mod uploads_view;
mod voice;
mod voice_view;
pub use voice::ToggleDictation;
pub(crate) use voice::bind_keys as bind_voice_keys;
pub(crate) use voice::mic_failed;
#[cfg(test)]
mod machine_scope_tests;
#[cfg(test)]
mod switch_tests;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use gpui::{App, Context, Entity, EventEmitter, Focusable, Subscription, Window, prelude::*};

use crate::data::desktop_api::{ApiError, DesktopApi};
use crate::i18n::Translate;
use crate::ui::{TextArea, TextAreaEvent, Toaster};

/// Past this the prompt scrolls inside the field (`max-h-[240px]`).
const INPUT_MAX_HEIGHT: f32 = 240.0;

/// What the conversation tells the composer about the open session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ComposerSession {
    /// The task (workspace) the conversation belongs to.
    pub task_id: Option<String>,
    pub session_id: Option<String>,
    pub provider_id: Option<String>,
    /// The account the conversation runs as (`None`: the system login); it
    /// keeps it while it stays on its provider.
    pub account_id: Option<String>,
    pub model: Option<String>,
    pub running: bool,
    pub aborted: bool,
    pub workspace_path: Option<String>,
    pub workspace_name: Option<String>,
    pub branch: Option<String>,
    pub usage_limit: Option<dcc_core::domain::usage_limit::SessionUsageLimit>,
    pub goal: Option<dcc_core::domain::goal::SessionGoal>,
    /// The task's project, for the per-project model pick.
    pub project_id: Option<String>,
    /// No conversation yet: the first prompt starts one.
    pub start: Option<crate::data::conversation::ThreadStart>,
    /// How another conversation of the task starts ("Nova sessão").
    pub new_thread: Option<crate::data::conversation::ThreadStart>,
    /// Follow-ups waiting for the running turn (`project_turn_queue`).
    pub queue: std::sync::Arc<Vec<dcc_core::domain::session::QueuedTurn>>,
    /// The latest turn's id and access level (`turn_access`).
    pub last_turn_access: Option<(String, dcc_core::domain::provider::ProviderApprovalPolicy)>,
    pub auto_resume: bool,
    pub context: Option<crate::data::conversation::ExecutionContext>,
}

/// `@container header-actions (max-width: …)`: the toolbar's labels give way
/// as the conversation narrows, the least needed first.
pub(crate) mod narrow {
    /// "Planejar" and "Objetivo" keep only their icons.
    pub const PLAN_LABELS: f32 = 720.0;
    /// The chip drops the effort (and the account).
    pub const EFFORT: f32 = 620.0;
    /// The approval menu keeps only its shield.
    pub const APPROVAL_LABEL: f32 = 500.0;
    /// The chip keeps only the provider's icon.
    pub const MODEL: f32 = 420.0;
}

impl ComposerSession {
    /// The field takes a prompt: a conversation, or a task about to start one.
    pub fn usable(&self) -> bool {
        self.session_id.is_some() || self.start.is_some()
    }

    /// Where the field's draft is kept: the conversation, else the task.
    pub fn draft_key(&self) -> Option<String> {
        self.session_id.clone().or_else(|| {
            self.start
                .as_ref()
                .map(|start| format!("task:{}", start.workspace_id))
        })
    }
}

/// What the field held when it was sent, and whose it was.
pub(crate) struct Sent {
    key: Option<String>,
    text: String,
    /// The side answer that went quoted with it.
    quote: Option<reply::Quote>,
}

/// Something the conversation should do after the composer acted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComposerEvent {
    /// A turn was sent or stopped: read the history again now.
    Refresh,
    /// A conversation the composer just started elsewhere in the task.
    OpenSession(String),
    /// "Abrir terminal" on the setup warning.
    OpenTerminal,
    /// A thumbnail above the field: the image full size.
    OpenImage(String),
    /// The task's port under the composer: that address in the Browser.
    OpenUrl(String),
    /// The quick composer's send: the host creates the task, starts the
    /// conversation and sends this.
    QuickSubmit(Box<QuickTurn>),
    /// `/btw …`: a question for the side panel ("À parte").
    SideQuestion(String),
}

/// What the quick composer's host launches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickTurn {
    pub prompt: String,
    pub options: crate::data::desktop_api::TurnOptions,
    pub provider_id: String,
    pub model_id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Busy {
    Sending,
    Stopping,
    Queueing,
    Steering,
}

pub struct Composer {
    pub(crate) input: Entity<TextArea>,
    /// The composer's width at the last frame (`@container header-actions`).
    pub(crate) width: std::rc::Rc<std::cell::Cell<f32>>,
    pub(crate) session: ComposerSession,
    /// In the quick composer: the send goes to the host (`QuickSubmit`).
    pub(crate) quick: bool,
    /// The quick composer's host says why nothing goes now.
    pub(crate) quick_held: bool,
    /// In a floating conversation (`float_surface`): one narrow bar.
    pub(crate) float: bool,
    /// The other composers' choices this one has read (`catch_up_settings`).
    settings_seen: u64,
    /// Drafts by conversation, also kept on disk.
    drafts: drafts::Drafts,
    /// Per conversation, the turn whose access level the chip took last.
    access_synced: HashMap<String, String>,
    pub(crate) busy: Option<Busy>,
    /// Where the turns go instead of the desktop's own endpoint (tests).
    pub(crate) endpoint: Option<DesktopApi>,
    /// The `@arquivo` popup, while open.
    pub(crate) mention: Option<mentions::MentionMenu>,
    pub(crate) files: Option<mentions::FileList>,
    files_loading: bool,
    /// The desktop's providers, as its composer sees them.
    pub(crate) catalog: Option<std::sync::Arc<Vec<dcc_core::domain::provider::ProviderDescriptor>>>,
    pub(crate) catalog_at: Option<std::time::Instant>,
    catalog_loading: bool,
    /// Who a machine's agents run as, for a task there.
    pub(crate) machine_accounts: machine_scope::MachineAccounts,
    /// The CLIs' own model lists, being read for the picker.
    cli_models_read: Option<gpui::Task<()>>,
    pub(crate) settings: crate::data::composer_settings::ComposerSettings,
    pub(crate) approval_menu_open: bool,
    /// The + menu is open.
    pub(crate) attach_open: bool,
    /// "Ativar acesso completo?" waits for an answer.
    pub(crate) confirm_full_access: bool,
    /// The conversation so far, for a provider handoff.
    pub(crate) history: std::sync::Arc<Vec<dcc_core::domain::timeline::TimelineMessage>>,
    pub(crate) picker: picker::PickerState,
    /// The account picked per provider, under the picker's tabs.
    pub(crate) accounts: accounts::Accounts,
    /// The selected provider's plan usage, under the picker's effort.
    pub(crate) account_usage: account_usage::AccountUsage,
    /// A strip's action (resume, goal, auto-resume) on its way.
    pub(crate) strip_busy: Option<strips::StripAction>,
    /// The other accounts a task stopped by its usage limit can continue on.
    pub(crate) limit_accounts: limit_accounts::LimitAccounts,
    /// The execution-mode explainer under the composer.
    pub(crate) mode_open: bool,
    /// "Detalhes da tarefa" shows the port, the project and the branch:
    /// the footer leaves them out.
    pub(crate) details_beside: bool,
    /// A local-direct task's branch, before and after it starts.
    pub(crate) local_branch: Option<Entity<local_branch::LocalBranchPicker>>,
    pub(crate) objective: objective::ObjectiveState,
    /// A queue tray action on its way.
    pub(crate) queue_busy: Option<queue::QueueAction>,
    /// The Appshots window picker, while open.
    pub(crate) appshots: Option<(Entity<appshots::AppshotsDialog>, Subscription)>,
    /// An image of the field being drawn on, while open.
    pub(crate) annotator: Option<(Entity<annotate::ImageAnnotator>, Subscription)>,
    /// Each drawn copy in the field, by its path: what it was drawn from, so
    /// the pencil on it opens the original with the marks still editable.
    annotated: std::collections::HashMap<String, annotate::Annotated>,
    /// An answer brought from "À parte", or a passage replied to, quoted
    /// ahead of the next message.
    pub(crate) quote: Option<reply::Quote>,
    /// A task started from an issue, before its first message.
    pub(crate) issue_strip: issue_strip::IssueStrip,
    /// Voice dictation (⌘⇧D): the microphone, the live text, the download.
    pub(crate) voice: voice::VoiceState,
    /// The field's files on their way to the task's machine.
    pub(crate) uploads: uploads::Uploads,
    _input_events: Subscription,
    _drafts: Subscription,
    /// What the field shows of a draft written in another window: showing it
    /// is no writing, so it never goes back over the words being typed.
    followed: Option<String>,
    _input_changes: Subscription,
}

impl EventEmitter<ComposerEvent> for Composer {}

impl Composer {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = cx.t("composer.placeholder.default");
        let input = cx.new(|cx| {
            TextArea::new(window, cx)
                .with_placeholder(placeholder)
                .with_max_height(INPUT_MAX_HEIGHT)
                .with_lists()
                .with_attachments()
        });
        let input_events = cx.subscribe_in(
            &input,
            window,
            |this, _, event: &TextAreaEvent, window, cx| match event {
                // Enter while dictating: the rest is decoded, then it sends.
                TextAreaEvent::Submitted
                    if matches!(this.voice.phase, voice::VoicePhase::Recording(_)) =>
                {
                    this.finish_dictation(true, window, cx)
                }
                TextAreaEvent::Submitted => this.send(window, cx),
                TextAreaEvent::Changed => this.remember_draft(cx),
                TextAreaEvent::MenuUp => this.move_mention(-1, cx),
                TextAreaEvent::MenuDown => this.move_mention(1, cx),
                TextAreaEvent::MenuAccept => this.accept_mention(None, cx),
                TextAreaEvent::Cancelled => {
                    if !this.cancel_dictation(cx) {
                        this.close_mention(cx)
                    }
                }
                TextAreaEvent::PastedNonText => this.paste_image(cx),
                TextAreaEvent::PastedFiles(paths) => this.add_paths(paths.clone(), cx),
                TextAreaEvent::Blurred => {}
            },
        );
        // Typing or moving the caret may open, filter or close the popup.
        let input_changes = cx.observe(&input, |this, _, cx| this.update_mention(cx));
        Self {
            input,
            width: Default::default(),
            session: ComposerSession::default(),
            quick: false,
            quick_held: false,
            float: false,
            settings_seen: 0,
            drafts: drafts::Drafts::open(),
            access_synced: HashMap::new(),
            busy: None,
            endpoint: None,
            mention: None,
            files: None,
            files_loading: false,
            // The built-in descriptors until the desktop's live list arrives.
            catalog: Some(std::sync::Arc::new(
                dcc_providers::offline_catalog().providers,
            )),
            catalog_at: None,
            catalog_loading: false,
            machine_accounts: Default::default(),
            cli_models_read: None,
            settings: settings::load_settings(),
            approval_menu_open: false,
            attach_open: false,
            confirm_full_access: false,
            history: Default::default(),
            picker: picker::PickerState::new(window, cx),
            accounts: Default::default(),
            account_usage: Default::default(),
            strip_busy: None,
            limit_accounts: Default::default(),
            mode_open: false,
            details_beside: false,
            local_branch: None,
            objective: objective::ObjectiveState::new(window, cx),
            queue_busy: None,
            appshots: None,
            annotator: None,
            annotated: Default::default(),
            quote: None,
            issue_strip: Default::default(),
            voice: Default::default(),
            uploads: Default::default(),
            _input_events: input_events,
            _drafts: cx.observe_global::<drafts::Changed>(Self::follow_draft),
            followed: None,
            _input_changes: input_changes,
        }
    }

    /// Follows the conversation: switching sessions swaps the draft.
    /// `turnSettingsDisabled`: the model, the approval and "Planejar" wait
    /// while a turn runs; the running turn keeps what it was sent with, and a
    /// follow-up queued meanwhile must not switch provider under it.
    pub(crate) fn turn_settings_disabled(&self) -> bool {
        !self.session.usable() || self.session.running
    }

    /// Over the bar; under it in the quick composer, whose window grows down.
    pub(crate) fn menu_side(&self) -> crate::ui::popover::PopoverSide {
        if self.quick {
            crate::ui::popover::PopoverSide::Bottom
        } else {
            crate::ui::popover::PopoverSide::Top
        }
    }

    /// Whether the toolbar is wider than `max` (unknown before the first frame).
    pub(crate) fn fits(&self, max: f32) -> bool {
        // The floating bar has little else: only the approval loses its name.
        if self.float {
            return max != narrow::APPROVAL_LABEL;
        }
        let width = self.width.get();
        width == 0.0 || width > max
    }

    pub fn set_session(&mut self, session: ComposerSession, cx: &mut Context<Self>) {
        if session == self.session {
            return;
        }
        let switched = session.draft_key() != self.session.draft_key();
        self.session = session;
        self.sync_turn_access();
        // The chip names the account: read them once.
        if crate::data::account_selection::known().is_none() && !cfg!(test) {
            self.refresh_accounts(cx);
        }
        self.sync_limit_accounts(cx);
        if switched {
            let draft = self
                .session
                .draft_key()
                .and_then(|id| self.drafts.get(&id))
                .unwrap_or_default();
            let parts = prompt::parts_of(&draft);
            self.input
                .update(cx, |input, cx| input.set_parts(parts, cx));
            self.mention = None;
        }
        self.sync_objective(switched, cx);
        self.sync_issue(cx);
        let disabled = !self.session.usable();
        let placeholder = cx.t(self.placeholder_key(self.plan_mode()));
        self.input.update(cx, |input, cx| {
            input.set_disabled(disabled, cx);
            input.set_placeholder(placeholder, cx);
        });
        if !disabled {
            self.refresh_catalog(cx);
        }
        self.sync_local_branch(cx);
        self.sync_uploads(cx);
        cx.notify();
    }

    /// The same conversation was written on in another window, or sent.
    fn follow_draft(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.session.draft_key() else {
            return;
        };
        let draft = self.drafts.get(&key).unwrap_or_default();
        let shown = self.prompt(cx);
        if draft == shown || (draft.is_empty() && shown.trim().is_empty()) {
            return;
        }
        let parts = prompt::parts_of(&draft);
        self.input
            .update(cx, |input, cx| input.set_parts(parts, cx));
        self.followed = Some(self.prompt(cx));
    }

    /// The draft another window left for this conversation, when the field
    /// has nothing of its own.
    pub fn adopt_draft(&mut self, cx: &mut Context<Self>) {
        if !self.prompt(cx).trim().is_empty() {
            return;
        }
        let draft = self
            .session
            .draft_key()
            .and_then(|key| self.drafts.get(&key));
        if let Some(draft) = draft {
            let parts = prompt::parts_of(&draft);
            self.input
                .update(cx, |input, cx| input.set_parts(parts, cx));
        }
    }

    pub fn set_history(
        &mut self,
        history: std::sync::Arc<Vec<dcc_core::domain::timeline::TimelineMessage>>,
    ) {
        self.history = history;
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        let handle = self.input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    }

    /// "Mencionar no chat" / a file dropped from the code column: `@path`
    /// at the caret, then the field takes the focus.
    pub fn mention_file(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.session.usable() {
            return;
        }
        let chip = crate::ui::text_area::Chip::File(path.to_string());
        self.input.update(cx, |input, cx| {
            input.insert_chip(chip, None, cx);
            input.insert(" ", cx);
        });
        self.focus(window, cx);
    }

    /// `appendComposerText`: a request from elsewhere (a failed delivery, PR
    /// conversations) after what is there, a blank line between; false when
    /// the composer can't take it.
    pub fn append_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.session.usable() || text.trim().is_empty() {
            return false;
        }
        self.input.update(cx, |input, cx| {
            let lead = if input.text().trim().is_empty() {
                ""
            } else {
                "\n\n"
            };
            input.append_text(&format!("{lead}{text}"), cx);
        });
        self.focus(window, cx);
        true
    }

    /// Puts text in the field (the continuation prompt), replacing the draft.
    pub fn replace_draft(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let parts = prompt::parts_of(text);
        self.input
            .update(cx, |input, cx| input.set_parts(parts, cx));
        self.focus(window, cx);
    }

    fn remember_draft(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session.draft_key() else {
            return;
        };
        let text = self.prompt(cx);
        let followed = self.followed.take().is_some_and(|shown| shown == text);
        if !followed && self.drafts.set(session, text) {
            self.drafts.save_later(cx);
        }
        self.sync_uploads(cx);
        cx.notify();
    }

    /// What would be sent now: the text with its chips as `@path`.
    pub(crate) fn prompt(&self, cx: &App) -> String {
        let input = self.input.read(cx);
        prompt::serialize(input.text(), &input.chips())
    }

    /// Something to send, and nobody waiting on the desktop. While a turn
    /// runs it goes to the queue (`canQueueActiveTurn`).
    pub(crate) fn can_send(&self, cx: &App) -> bool {
        (self.session.session_id.is_some() || self.new_task_pick().is_some())
            && self.busy.is_none()
            && !self.quick_held
            && !self.uploads_hold(cx)
            && !self.prompt(cx).trim().is_empty()
            && machine_away::away(self).is_none()
    }

    /// Enter or the send button; Enter while the agent works queues.
    pub(crate) fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_send(cx) || self.send_side_question(cx) {
            return;
        }
        if self.session.running {
            self.follow_up(queue::FollowUp::Queue, cx);
            return;
        }
        let prompt = self.with_quote(self.prompt(cx), cx);
        self.submit(prompt, None, true, window, cx);
    }

    /// "Tentar de novo": the interrupted turn's prompt again, linked to it.
    pub fn retry(
        &mut self,
        prompt: String,
        turn_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session.session_id.is_none() || self.busy.is_some() {
            return;
        }
        self.submit(prompt, Some(turn_id), false, window, cx);
    }

    /// "Continuar": reopens the session when it was stopped and leaves the
    /// continuation prompt in the field for the person to send.
    pub fn continue_interrupted(
        &mut self,
        original: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let preamble = cx.t("conversation.message.continuePrompt").to_string();
        let label = cx.t("conversation.message.originalPrompt").to_string();
        let text = continuation_prompt(original.as_deref(), &preamble, &label);
        if self.session.aborted
            && let Some(session) = self.session.session_id.clone()
        {
            let endpoint = self.endpoint.clone();
            let failure = cx.t("conversation.message.resumeFailed");
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { api(endpoint)?.resume(&session) })
                    .await;
                let _ = this.update(cx, |_, cx| {
                    if let Err(error) = result {
                        report(error, failure, cx);
                    }
                    cx.emit(ComposerEvent::Refresh);
                });
            })
            .detach();
        }
        self.replace_draft(&text, window, cx);
    }

    /// A turn the composer writes itself (the goal's resume or clear):
    /// sent as is, never in plan mode (`sendGoalPrompt`).
    pub(crate) fn send_text(&mut self, prompt: &str, cx: &mut Context<Self>) {
        if self.session.session_id.is_none() || self.busy.is_some() {
            return;
        }
        let options = crate::data::desktop_api::TurnOptions {
            plan_mode: false,
            ..self.turn_options(prompt)
        };
        self.dispatch(prompt.to_string(), None, options, false, cx);
    }

    fn submit(
        &mut self,
        prompt: String,
        retry_of: Option<String>,
        from_field: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options = if retry_of.is_some() {
            self.retry_options(&prompt)
        } else {
            self.turn_options(&prompt)
        };
        self.dispatch(prompt, retry_of, options, from_field, cx);
    }

    fn dispatch(
        &mut self,
        prompt: String,
        retry_of: Option<String>,
        options: crate::data::desktop_api::TurnOptions,
        from_field: bool,
        cx: &mut Context<Self>,
    ) {
        if self.quick {
            if retry_of.is_none()
                && let Some(pick) = self.new_task_pick()
            {
                let turn = Box::new(QuickTurn {
                    prompt,
                    options,
                    provider_id: pick.provider_id,
                    model_id: pick.model_id,
                });
                // Files still going to the machine: the launch waits.
                if self.files_going() {
                    self.wait_for_files(uploads::After::Quick(turn), cx);
                } else {
                    cx.emit(ComposerEvent::QuickSubmit(turn));
                }
            }
            return;
        }
        let Some(session) = self.session.session_id.clone() else {
            if retry_of.is_none() {
                self.first_send(prompt, options, from_field, cx);
            }
            return;
        };
        let resume_first = self.session.aborted && retry_of.is_some();
        let handoff = options
            .provider_id
            .clone()
            .map(|destination| handoff::HandoffRequest {
                source_provider: self.session.provider_id.clone(),
                destination_provider: destination,
                workspace_name: self.session.workspace_name.clone(),
                workspace_path: self.session.workspace_path.clone(),
                task_id: self.session.task_id.clone(),
                branch: self.session.branch.clone(),
                history: self.history.clone(),
                prompt: prompt.clone(),
                db_path: crate::data::loader::database_path(),
            });
        let endpoint = self.endpoint.clone();
        let failure = if retry_of.is_some() {
            cx.t("conversation.message.retryFailed")
        } else {
            cx.t("native.sendFailed")
        };
        let launch = launch::Launch {
            key: self.session.draft_key(),
            busy: Busy::Sending,
            from_field,
            failure,
            work: Box::new(move |_| {
                let api = api(endpoint)?;
                let mut options = options;
                if let Some(request) = handoff {
                    options.tool_instructions =
                        dcc_core::domain::turn_instructions::merge_tool_instructions(
                            options.tool_instructions.as_deref(),
                            handoff::build(&request).as_deref(),
                        );
                }
                if resume_first {
                    api.resume(&session)?;
                }
                api.send_turn(&session, &prompt, retry_of.as_deref(), &options)?;
                Ok(launch::Landed::Started)
            }),
        };
        self.launch(launch, cx);
    }

    /// The quick composer's launch was accepted: the field and its draft go.
    pub fn clear_quick(&mut self, cx: &mut Context<Self>) {
        self.clear_field(cx);
        cx.notify();
    }

    /// The field and its draft go the moment a prompt is sent
    /// (`submitComposerDraftOptimistically`), so a task opened before the
    /// desktop answers neither loses its own draft nor brings the sent
    /// prompt back.
    pub(crate) fn take_field(&mut self, cx: &mut Context<Self>) -> Sent {
        let sent = Sent {
            key: self.session.draft_key(),
            text: self.prompt(cx),
            quote: self.quote.take(),
        };
        self.clear_field(cx);
        sent
    }

    /// A send that failed puts its prompt back where it came from: in the
    /// field when it is still that conversation's and empty, else in that
    /// conversation's draft when it has none.
    pub(crate) fn restore_field(&mut self, sent: Sent, cx: &mut Context<Self>) {
        let Some(key) = sent.key else {
            return;
        };
        if self.session.draft_key().as_ref() == Some(&key) {
            if self.quote.is_none() {
                self.quote = sent.quote;
            }
            if self.prompt(cx).trim().is_empty() {
                let parts = prompt::parts_of(&sent.text);
                self.input
                    .update(cx, |input, cx| input.set_parts(parts, cx));
            }
        } else if self.drafts.get(&key).is_none() && self.drafts.set(key, sent.text) {
            self.drafts.save_later(cx);
        }
    }

    /// Whether the field still belongs to the conversation a send left.
    pub(crate) fn still_on(&self, key: &Option<String>) -> bool {
        key.is_some() && self.session.draft_key() == *key
    }

    fn clear_field(&mut self, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.set_text("", cx));
        if let Some(session) = &self.session.draft_key()
            && self.drafts.take(session).is_some()
        {
            self.drafts.save_later(cx);
        }
    }

    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session.session_id.clone() else {
            return;
        };
        if self.busy.is_some() {
            return;
        }
        let endpoint = self.endpoint.clone();
        let failure = cx.t("native.stopFailed");
        self.busy = Some(Busy::Stopping);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api(endpoint)?.abort(&session) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                if let Err(error) = result {
                    report(error, failure, cx);
                }
                cx.emit(ComposerEvent::Refresh);
                cx.notify();
            });
        })
        .detach();
    }
}

fn api(endpoint: Option<DesktopApi>) -> Result<DesktopApi, ApiError> {
    endpoint
        .or_else(DesktopApi::load)
        .ok_or(ApiError::DesktopClosed)
}

fn report(error: ApiError, failure: gpui::SharedString, cx: &mut App) {
    match error {
        ApiError::DesktopClosed => Toaster::error(cx.t("native.desktopClosed"), cx),
        error => Toaster::error_with(failure, error.to_string(), cx),
    }
}

/// `buildSafeContinuationPrompt`
pub fn continuation_prompt(original: Option<&str>, preamble: &str, label: &str) -> String {
    match original
        .map(str::trim)
        .filter(|original| !original.is_empty())
    {
        Some(original) => format!("{}\n\n{}:\n{original}", preamble.trim(), label.trim()),
        None => preamble.trim().to_string(),
    }
}

impl Focusable for Composer {
    fn focus_handle(&self, cx: &App) -> gpui::FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        surface::render(self, window, cx)
    }
}
