//! Screen 2: a task's conversation (`ActiveThreadViewport`). Reads the
//! session the desktop opens for the task and shows its history the way the
//! desktop does — prompts, one assistant row per turn with its activity,
//! delegation cards and system notes — following new events while it is open.
//! Read-only for now: answering, approving and sending stay in the desktop.

mod activity;
pub(crate) mod approval_reason;
mod assistant_row;
pub(crate) mod attached;
mod audio;
mod cards;
mod delegation_card;
pub(crate) mod details_card;
pub(crate) mod find;
mod find_bar;
pub(crate) mod float;
mod hand_to;
pub(crate) mod origin;

pub use find_bar::OpenThreadFind;
pub(crate) use find_bar::bind_keys;
pub use side_panel::ToggleSideQuestions;
pub(crate) mod header;
#[cfg(test)]
mod header_tests;
pub(crate) mod hover_actions;
pub(crate) mod image;
pub(crate) mod paced;
mod permission_panel;
mod project_offer;
mod proposal_card;
mod test_code;
mod test_files;
pub(crate) mod test_proof;
mod test_run_card;
#[cfg(test)]
mod test_run_card_tests;
#[cfg(test)]
mod proposal_card_tests;
mod reply_selection;
#[cfg(test)]
mod reply_selection_tests;
mod requests;
mod review_strip;
mod turn_problems;
#[cfg(test)]
mod turn_problems_tests;
mod rewind;
mod scroll_jump;
mod streaming_markdown;
mod selection;
pub(crate) mod side_panel;
mod system_rows;
#[cfg(test)]
pub(crate) mod tests;
mod tool_row;
mod trail;
mod user_row;
mod video;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::time::{Duration, Instant};

use dcc_core::domain::timeline::{Role, TimelineMessage};
use gpui::{
    AnyElement, App, Context, Entity, FollowMode, ListAlignment, ListState, MouseButton,
    SharedString, Task, Window, div, list, prelude::*, px,
};

use crate::data::conversation::{self, Conversation, EventCache};
use crate::data::task_place::TaskPlace;
use crate::data::{loader, time};
use crate::i18n::{I18n, Locale, Translate};
use crate::markdown::{Block, parse};
use crate::screens::composer::{Composer, ComposerEvent, ComposerSession};
use crate::theme::ActiveTheme;
use crate::ui::ListScrollbar;

/// How often an open conversation looks for new events.
const REFRESH_LIVE: Duration = Duration::from_millis(800);
const REFRESH_IDLE: Duration = Duration::from_secs(3);
/// A machine's conversation without word from its stream.
const REFRESH_MACHINE: Duration = Duration::from_secs(15);
/// Mascot step and live clock while a turn runs.
const LIVE_STEP: Duration = Duration::from_millis(450);
/// The thread list starts its trail gutter at this width (`@container 54rem`).
const TRAIL_WIDTH: f32 = 864.0;
/// The conversation and its composer share one centered column, so a wide
/// window does not leave the replies on the left and the person's messages
/// on the far right (T3's `--chat-content-max-width`).
pub(crate) const CONTENT_WIDTH: f32 = 832.0;

/// A streaming text's reveal, the length last laid out and its blocks.
type PacedProse = (paced::Paced, usize, Rc<Vec<Block>>);

/// What the conversation asks of the rest of the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConversationEvent {
    /// "Revisar mudanças" / "Revisar": a delegation's changes in the code column.
    ReviewDelegation {
        id: String,
        /// A file chip: that file's diff opens on the stage too.
        path: Option<String>,
    },
    /// "Ver mudanças" (a floating conversation's result).
    SeeChanges,
    /// The task's terminal dock, on its worktree.
    OpenTerminal,
    /// "Arquivos" of a conversation without a project: its files open, or
    /// close.
    ToggleFiles,
    /// The header's Globe: the Browser opens, or closes.
    ToggleBrowser,
    /// The task's port: the Browser opens on this address.
    OpenBrowserAt(String),
    /// The header's phone: the iOS Simulator panel opens, or closes.
    ToggleDevice,
    /// "Buscar sessões passadas".
    OpenSessionSearch,
    /// "Abrir no editor" with this editor (it becomes the preferred one).
    OpenInEditor(&'static str),
    /// A step of the task's origin: that agent's conversation.
    OpenAgentRoom { agent_id: String },
    /// The task's issue chip: "Ver no hub".
    OpenIssue(String),
    /// The turn's recap: "Ver Problemas" in that checkout, its first
    /// file open if none is.
    ShowProblems {
        root: String,
        path: String,
        line: u32,
    },
}

impl gpui::EventEmitter<ConversationEvent> for ConversationView {}

pub struct ConversationView {
    pub(crate) composer: Entity<Composer>,
    /// In a floating window: the thread and its composer alone, compact.
    float: Option<float::Floating>,
    /// The agent's screen while it uses the computer (the shell's).
    pub(crate) computer_preview:
        Option<Entity<crate::screens::computer_use::preview::ComputerPreview>>,
    /// A task just created: the composer takes the focus at the next frame.
    focus_composer: bool,
    /// The machine the task on screen runs on; none for this computer.
    machine: Option<String>,
    /// Text for the composer once the conversation can take it (a note's task).
    prefill: Option<String>,
    _composer_events: gpui::Subscription,
    /// "À parte": questions on the side about this conversation.
    pub(crate) side: Entity<side_panel::SidePanel>,
    _side_events: gpui::Subscription,
    /// The task list, for the menu of a conversation without a project.
    pub(crate) sidebar: Option<gpui::WeakEntity<crate::screens::sidebar::Sidebar>>,
    task_id: Option<String>,
    wanted_session: Option<String>,
    data: Option<Rc<Conversation>>,
    loading: bool,
    list: ListState,
    /// Disclosures the person opened (folds, tool details, reports…).
    open: HashSet<SharedString>,
    /// How many steps each long run shows (`RUN_PAGE_SIZE` pages).
    run_limits: HashMap<SharedString, usize>,
    markdown: RefCell<HashMap<u64, Rc<Vec<Block>>>>,
    /// Replies still arriving: one parse each, replaced as they grow.
    streaming_markdown: streaming_markdown::StreamingMarkdown,
    /// Streaming prose being revealed, with what was last laid out.
    paced: RefCell<HashMap<SharedString, PacedProse>>,
    /// The thread's selected text, and the keyboard it takes for ⌘C.
    selection: crate::markdown::selection::Selection,
    focus: gpui::FocusHandle,
    /// "Copiar" open at this point after a right click on the selection.
    copy_menu: Option<gpui::Point<gpui::Pixels>>,
    /// "Responder" and "Perguntar à parte" offered where a selection ended.
    selection_bar: Option<gpui::Point<gpui::Pixels>>,
    /// An attached image opened full size.
    image_open: Option<String>,
    /// Frames this view drew (the shell's cache test).
    #[cfg(test)]
    pub(crate) renders: std::cell::Cell<usize>,
    /// A wake-up for the reveal's next step is already scheduled.
    paced_wake: Rc<std::cell::Cell<bool>>,
    mascot_frame: bool,
    now_ms: i64,
    /// The list's width at the last frame (rows can't ask the list while it
    /// lays them out).
    viewport_width: f32,
    scrolled_at: Option<Instant>,
    _scrollbar_fade: Option<Task<()>>,
    _refresh: Option<Task<()>>,
    /// Wakes the refresh loop early (after an answer is sent).
    refresh_wake: Option<futures::channel::mpsc::UnboundedSender<()>>,
    pub(crate) requests: requests::Requests,
    /// The header's own state (counts it shows, a close it asks about).
    pub(crate) header: header::HeaderState,
    /// The header's delivery buttons (set and heard by the shell).
    pub(crate) delivery: Entity<header::delivery::DeliveryButtons>,
    /// The details card's delivery section, set with the header's buttons.
    pub(crate) delivery_card: Entity<details_card::delivery::DeliveryCard>,
    /// "Detalhes da tarefa" shows to the right (`details_card`).
    pub(crate) details_beside: bool,
    /// A task's conversation that could show it, given room.
    details_wanted: bool,
    /// The conversation's area, measured as it is laid out.
    stage_width: Rc<std::cell::Cell<f32>>,
    /// The agents that can work in the task (`header::task_team`).
    pub(crate) team: Entity<header::task_team::TaskTeam>,
    /// "Passar para um agente…": the task and the agent, until it is read.
    hand: Option<(String, String)>,
    /// "Buscar na conversa", while open.
    find: Option<find_bar::FindBar>,
    /// Where the task came from, when an agent opened it (`origin`).
    pub(crate) origin: origin::TaskOriginState,
    /// The agent the task belongs to (`origin`'s "trabalhando:").
    working_agent: Option<origin::WorkingAgent>,
    /// `ConversationTrail`, in the left gutter of a wide thread.
    trail: trail::TrailState,
    /// The trail's stops, kept until the history changes.
    trail_memo: trail::TrailMemo,
    /// Something arrived while the person read away from the end.
    new_activity: bool,
    /// "Editar a partir daqui": its plan, dialog and outcome.
    rewind: rewind::RewindState,
    /// Task proposals waiting on the person: briefs being edited, answers.
    proposals: proposal_card::ProposalCards,
    /// An agent's tests waiting on the person: answers and failures.
    tests: test_run_card::TestCards,
    proofs: test_proof::Proofs,
    test_files: test_files::TestFiles,
    test_code: test_code::CodeField,
    /// "Isto já tem código" (`project_offer`).
    project_offer: project_offer::ProjectOffer,
    /// What the last turn left broken (`turn_problems`).
    _turn_checks: gpui::Subscription,
    _clock: Task<()>,
}

impl ConversationView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let team = cx.new(|_| header::task_team::TaskTeam::default());
        let composer = cx.new(|cx| Composer::new(window, cx));
        let composer_events =
            cx.subscribe_in(
                &composer,
                window,
                |view, _, event: &ComposerEvent, window, cx| match event {
                    ComposerEvent::Refresh => view.refresh_now(cx),
                    ComposerEvent::OpenSession(session) => view.open_session(session.clone(), cx),
                    ComposerEvent::OpenTerminal => cx.emit(ConversationEvent::OpenTerminal),
                    ComposerEvent::OpenUrl(url) => {
                        cx.emit(ConversationEvent::OpenBrowserAt(url.clone()))
                    }
                    ComposerEvent::OpenImage(path) => {
                        view.image_open = Some(path.clone());
                        cx.notify();
                    }
                    // Only the quick composer sends this way.
                    ComposerEvent::QuickSubmit(_) => {}
                    ComposerEvent::SideQuestion(prompt) => {
                        let prompt = prompt.clone();
                        view.side.update(cx, |side, cx| {
                            side.ask_about(None, Some(prompt), window, cx)
                        });
                    }
                },
            );
        let side = cx.new(|cx| side_panel::SidePanel::new(window, cx));
        let side_events = cx.subscribe_in(
            &side,
            window,
            |view, _, event: &side_panel::SidePanelEvent, window, cx| match event {
                side_panel::SidePanelEvent::Bring(answer) => {
                    let answer = answer.clone();
                    view.composer.update(cx, |composer, cx| {
                        composer.set_quote(Some(answer), window, cx)
                    });
                }
                side_panel::SidePanelEvent::Changed => cx.notify(),
            },
        );
        // A short thread starts under the header and grows down; a long one
        // keeps to its end while the person reads there (`use-stick-to-bottom`).
        let list = ListState::new(0, ListAlignment::Top, px(800.0));
        list.set_follow_mode(FollowMode::Tail);
        let weak = cx.weak_entity();
        list.set_scroll_handler(move |_, _, cx| {
            let _ = weak.update(cx, |view: &mut ConversationView, cx| view.list_scrolled(cx));
        });
        Self {
            composer,
            float: None,
            computer_preview: None,
            focus_composer: false,
            machine: None,
            prefill: None,
            _composer_events: composer_events,
            side,
            _side_events: side_events,
            sidebar: None,
            task_id: None,
            wanted_session: None,
            data: None,
            loading: false,
            list,
            open: HashSet::new(),
            run_limits: HashMap::new(),
            markdown: RefCell::new(HashMap::new()),
            streaming_markdown: Default::default(),
            paced: RefCell::new(HashMap::new()),
            paced_wake: Rc::default(),
            #[cfg(test)]
            renders: Default::default(),
            selection: Default::default(),
            selection_bar: None,
            focus: cx.focus_handle(),
            copy_menu: None,
            image_open: None,
            mascot_frame: false,
            now_ms: time::now_ms(),
            viewport_width: 0.0,
            scrolled_at: None,
            _scrollbar_fade: None,
            _refresh: None,
            refresh_wake: None,
            requests: requests::Requests::default(),
            header: header::HeaderState::default(),
            delivery: cx.new(|_| header::delivery::DeliveryButtons::default()),
            delivery_card: cx.new(|_| details_card::delivery::DeliveryCard::default()),
            details_beside: false,
            details_wanted: false,
            stage_width: Rc::default(),
            team,
            hand: None,
            find: None,
            origin: Default::default(),
            working_agent: None,
            trail: trail::TrailState::default(),
            trail_memo: trail::TrailMemo::default(),
            new_activity: false,
            proposals: Default::default(),
            tests: Default::default(),
            proofs: Default::default(),
            test_files: Default::default(),
            test_code: Default::default(),
            rewind: Default::default(),
            project_offer: Default::default(),
            _turn_checks: {
                let checks = crate::data::lsp::turns::turn_checks(cx);
                cx.observe(&checks, |view, _, cx| view.end_changed(cx))
            },
            _clock: Self::clock_loop(cx),
        }
    }

    pub fn task_id(&self) -> Option<&str> {
        self.task_id.as_deref()
    }

    /// Where a note comes from: the task's project, the task, the
    /// conversation and its title (else the task's name).
    pub fn note_source(&self) -> Option<(Option<String>, String, Option<String>, String)> {
        let data = self.data.as_ref()?;
        let title = data
            .session_id
            .as_ref()
            .and_then(|id| data.sessions.iter().find(|row| &row.id == id))
            .map(|row| row.title.clone())
            .filter(|title| !title.is_empty())
            .or_else(|| data.workspace_name.clone())
            .unwrap_or_default();
        Some((
            data.project_id.clone(),
            data.task_id.clone(),
            data.session_id.clone(),
            title,
        ))
    }

    /// Another conversation of the open task (a child's, from its card).
    pub(crate) fn open_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        if let Some(task_id) = self.task_id.clone() {
            self.open(&task_id, Some(session_id), cx);
        }
    }

    /// Shows `task_id`'s conversation: `session_id` when given, else the one
    /// the desktop opens first.
    pub fn open(&mut self, task_id: &str, session_id: Option<String>, cx: &mut Context<Self>) {
        let same_task = self.task_id.as_deref() == Some(task_id);
        if same_task && self.wanted_session == session_id && self.data.is_some() {
            return;
        }
        if !same_task {
            if self.float.is_none() {
                self.read_origin(task_id, cx);
            }
            self.open.clear();
            self.run_limits.clear();
            self.markdown.borrow_mut().clear();
            self.streaming_markdown.clear();
            self.paced.borrow_mut().clear();
            self.side.update(cx, |side, cx| side.set_parent(None, cx));
        }
        self.task_id = Some(task_id.to_string());
        self.wanted_session = session_id;
        // Another conversation: its find starts over.
        self.find = None;
        self.data = None;
        self.loading = true;
        self.list.reset(0);
        if !same_task {
            self.requests.clear();
        }
        self.rewind = Default::default();
        let (wake, woken) = futures::channel::mpsc::unbounded();
        self.refresh_wake = Some(wake);
        self._refresh = Some(self.refresh_loop(woken, cx));
        cx.notify();
    }

    /// The open task is gone: nothing of it stays on screen.
    pub(crate) fn close(&mut self, cx: &mut Context<Self>) {
        self.task_id = None;
        self.wanted_session = None;
        self.data = None;
        self.loading = false;
        self.find = None;
        self.list.reset(0);
        self.requests.clear();
        self.refresh_wake = None;
        self._refresh = None;
        cx.notify();
    }

    /// The open task's checkout (its worktree, else the project).
    /// The conversation shown, once read.
    pub fn data(&self) -> Option<&Conversation> {
        self.data.as_deref()
    }

    /// The session shown (a child's when one is open).
    pub fn shown_session(&self) -> Option<String> {
        self.data.as_ref().and_then(|data| data.session_id.clone())
    }

    pub fn workspace_path(&self) -> Option<String> {
        self.data
            .as_ref()
            .and_then(|data| data.workspace_path.clone())
    }

    /// The next frame focuses the composer (a task just created).
    pub fn focus_composer_soon(&mut self, cx: &mut Context<Self>) {
        self.focus_composer = true;
        cx.notify();
    }

    /// `workspaceComposerPrefill`: the text lands once the composer has the task.
    pub fn prefill_composer_soon(&mut self, text: String, cx: &mut Context<Self>) {
        self.prefill = Some(text);
        cx.notify();
    }

    /// Reads again now instead of at the next beat.
    pub(crate) fn refresh_now(&self, _cx: &mut Context<Self>) {
        if let Some(wake) = &self.refresh_wake {
            let _ = wake.unbounded_send(());
        }
    }

    fn refresh_loop(
        &self,
        mut woken: futures::channel::mpsc::UnboundedReceiver<()>,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let db_path = loader::database_path();
        let task_id = self.task_id.clone().unwrap_or_default();
        let wanted = self.wanted_session.clone();
        let wake = self.refresh_wake.clone();
        cx.spawn(async move |this, cx| {
            let mut cache = EventCache::default();
            // A machine's conversation wakes this loop as it happens.
            let mut follower: Option<crate::data::conversation_live::Follower> = None;
            loop {
                let (path, task, session) = (db_path.clone(), task_id.clone(), wanted.clone());
                let (loaded, kept) = cx
                    .background_executor()
                    .spawn(async move {
                        let loaded =
                            conversation::load(&path, &task, session.as_deref(), &mut cache);
                        (loaded, cache)
                    })
                    .await;
                cache = kept;
                let next = match loaded {
                    Ok(data) => Rc::new(data),
                    Err(error) => {
                        eprintln!("[dcc-native] conversation: {error:#}");
                        cx.background_executor().timer(REFRESH_IDLE).await;
                        continue;
                    }
                };
                crate::data::conversation_live::keep_following(&next, &mut follower, wake.as_ref());
                let running = next.running;
                if this.update(cx, |view, cx| view.apply(next, cx)).is_err() {
                    return;
                }
                // A machine's conversation is woken by its stream; the beat
                // only covers a stream that went quiet.
                let beat = cx.background_executor().timer(if follower.is_some() {
                    REFRESH_MACHINE
                } else if running {
                    REFRESH_LIVE
                } else {
                    REFRESH_IDLE
                });
                futures::future::select(Box::pin(beat), futures::StreamExt::next(&mut woken)).await;
                // Many events at once are read in one go.
                while woken.try_recv().is_ok() {}
            }
        })
    }

    /// A task's conversation as if it had been read, for other screens' tests.
    #[cfg(test)]
    pub(crate) fn show_loaded(&mut self, data: Conversation, cx: &mut Context<Self>) {
        self.task_id = Some(data.task_id.clone());
        self.loading = false;
        self.apply(Rc::new(data), cx);
    }

    /// A conversation as if it had just been read, for other screens' tests.
    #[cfg(test)]
    pub(crate) fn show_for_tests(&mut self, next: Conversation, cx: &mut Context<Self>) {
        self.task_id = Some(next.task_id.clone());
        self.loading = false;
        self.apply(Rc::new(next), cx);
    }

    /// A task that runs on a machine talks to that machine: its prompts,
    /// approvals and answers go through this computer's server to it. A
    /// local task goes back to this computer's API.
    fn route_to_machine(&mut self, next: &Conversation, cx: &mut Context<Self>) {
        let place = next
            .root_path
            .as_deref()
            .and_then(|root| TaskPlace::of(root, Some(&next.task_id)));
        let machine = place.as_ref().and_then(|place| place.machine.clone());
        if machine == self.machine {
            return;
        }
        self.machine = machine;
        // The task's machine takes its calls; none for this Mac.
        let api = place.and_then(|place| place.machine_api());
        self.requests.endpoint = api.clone();
        self.composer
            .update(cx, |composer, cx| composer.set_endpoint(api, cx));
    }

    fn apply(&mut self, next: Rc<Conversation>, cx: &mut Context<Self>) {
        if self.task_id.as_deref() != Some(next.task_id.as_str()) {
            return;
        }
        let was_loading = self.loading;
        self.loading = false;
        if let Some(current) = &self.data
            && current.same_as(&next)
        {
            if was_loading {
                cx.notify();
            }
            return;
        }
        let old_rows: &[TimelineMessage] = self.data.as_ref().map_or(&[], |data| &data.rows);
        let (span, count) = changed_span(old_rows, &next.rows);
        let strips_changed = self.data.as_ref().map(|data| review_strip::waiting(data))
            != Some(review_strip::waiting(&next));
        if self.data.is_none() {
            self.list.reset(next.rows.len() + 2);
            // A conversation opens at its end.
            self.list.set_follow_mode(FollowMode::Tail);
        } else if span.start != span.end || count > 0 {
            // Items are [top spacer, rows…, bottom spacer].
            self.list.splice(span.start + 1..span.end + 1, count);
            if self.away_from_end() {
                self.new_activity = true;
            }
        }
        if strips_changed || self.float.is_some() {
            let end = next.rows.len() + 1;
            self.list.remeasure_items(end..end + 1);
        }
        let session = ComposerSession {
            task_id: Some(next.task_id.clone()),
            session_id: next.session_id.clone(),
            provider_id: next.provider_id.clone(),
            account_id: next
                .session_id
                .as_ref()
                .and_then(|id| next.sessions.iter().find(|row| &row.id == id))
                .and_then(|row| row.account_id.clone()),
            model: next.model.clone(),
            running: next.running,
            aborted: next.aborted,
            workspace_path: next.workspace_path.clone(),
            workspace_name: next.workspace_name.clone(),
            branch: next.branch.clone(),
            usage_limit: next.usage_limit.clone(),
            goal: next.goal.clone(),
            queue: next.queue.clone(),
            last_turn_access: next.last_turn_access.clone(),
            start: next.start.clone(),
            new_thread: next.new_thread.clone(),
            project_id: next.project_id.clone(),
            auto_resume: next.auto_resume,
            context: next.context.clone(),
        };
        let history = next.rows.clone();
        self.route_to_machine(&next, cx);
        self.composer.update(cx, |composer, cx| {
            composer.set_history(history);
            composer.set_session(session, cx)
        });
        if self.float.is_some() {
            // No header, side panel or team beside it to keep up.
            self.data = Some(next);
            cx.notify();
            return;
        }
        let shown = next.session_id.clone();
        let (side_parent, side_api) = (shown.clone(), self.requests.endpoint.clone());
        self.side.update(cx, |side, cx| {
            // Asked on the computer that has the conversation.
            side.endpoint = side_api;
            side.set_parent(side_parent, cx)
        });
        let busy = next.sessions.iter().any(|row| row.running);
        // The agents' projects are this Mac's.
        let project = TaskPlace::project_here(&next.task_id).or_else(|| next.project_id.clone());
        let (task, machine) = (
            next.task_id.clone(),
            TaskPlace::machine_of_task(&next.task_id),
        );
        self.follow_origin(&task, machine.as_deref(), cx);
        self.team.update(cx, |team, cx| {
            team.set_busy(busy, cx);
            team.set_project(project, cx);
            team.set_task(task, machine, cx);
        });
        self.data = Some(next);
        self.follow_project_offer(cx);
        self.follow_ai_memory(shown, cx);
        if self.find.is_some() {
            self.search(false, cx);
        }
        self.run_hand(cx);
        cx.notify();
    }

    /// "Tentar de novo" on the interrupted last turn.
    pub(crate) fn retry(
        &mut self,
        prompt: String,
        turn_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composer.update(cx, |composer, cx| {
            composer.retry(prompt, turn_id, window, cx)
        });
    }

    /// "Continuar": the continuation prompt waits in the composer.
    pub(crate) fn continue_interrupted(
        &mut self,
        original: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composer.update(cx, |composer, cx| {
            composer.continue_interrupted(original, window, cx)
        });
    }

    /// Mascot steps and the live clock while a turn runs and the window is
    /// in front; otherwise the "há 5 minutos" stamps only need a beat every
    /// 30 seconds.
    fn clock_loop(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LIVE_STEP).await;
                let alive = this.update(cx, |view, cx| {
                    let now = time::now_ms();
                    let watched =
                        view.float.is_some() || crate::data::foreground::is_foreground(cx);
                    let live = watched
                        && view.data.as_ref().is_some_and(|data| data.running);
                    if !live && now - view.now_ms < 30_000 {
                        return;
                    }
                    view.now_ms = now;
                    view.mascot_frame = live && !view.mascot_frame;
                    cx.notify();
                });
                if alive.is_err() {
                    return;
                }
            }
        })
    }

    fn list_scrolled(&mut self, cx: &mut Context<Self>) {
        self.scrolled_at = Some(Instant::now());
        self._scrollbar_fade = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(crate::ui::scrollbar::SCROLLBAR_LINGER + Duration::from_millis(50))
                .await;
            let _ = this.update(cx, |_, cx| cx.notify());
        }));
        cx.notify();
    }

    pub(crate) fn is_open(&self, key: &str) -> bool {
        self.open.contains(key)
    }

    pub(crate) fn toggle(&mut self, key: SharedString, cx: &mut Context<Self>) {
        if !self.open.remove(&key) {
            self.open.insert(key);
        }
        cx.notify();
    }

    pub(crate) fn run_limit(&self, key: &str, page: usize) -> usize {
        self.run_limits.get(key).copied().unwrap_or(page)
    }

    pub(crate) fn show_earlier(&mut self, key: SharedString, page: usize, cx: &mut Context<Self>) {
        let limit = self.run_limit(&key, page) + page;
        self.run_limits.insert(key, limit);
        cx.notify();
    }

    /// Parsed once per distinct text; rows re-render every frame they show.
    pub(crate) fn markdown(&self, text: &str) -> Rc<Vec<Block>> {
        self.cached_markdown(text, false)
    }

    /// A reply's text: one slot while it arrives, the shared cache once done.
    pub(crate) fn reply_markdown(&self, id: &str, text: &str, streaming: bool) -> Rc<Vec<Block>> {
        if streaming {
            return self.streaming_markdown.blocks(id, text, parse);
        }
        self.streaming_markdown.finish(id);
        self.markdown(text)
    }

    /// The person's own message, its line breaks kept.
    pub(crate) fn prompt_markdown(&self, text: &str) -> Rc<Vec<Block>> {
        self.cached_markdown(text, true)
    }

    fn cached_markdown(&self, text: &str, prompt: bool) -> Rc<Vec<Block>> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (prompt, text).hash(&mut hasher);
        let key = hasher.finish();
        self.markdown
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| {
                Rc::new(if prompt {
                    crate::markdown::parse_prompt(text)
                } else {
                    parse(text)
                })
            })
            .clone()
    }

    /// Streaming prose as far as the reveal got, with the caret, waking
    /// again at its next step while there is more to show. A timer, not
    /// every display frame: each frame lays the whole window out.
    pub(crate) fn paced_markdown(
        &self,
        key: &str,
        target: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Rc<Vec<Block>> {
        let mut paced = self.paced.borrow_mut();
        let (state, laid_out, blocks) = paced
            .entry(SharedString::from(key.to_string()))
            .or_insert_with(|| (paced::Paced::new(target), usize::MAX, Rc::new(Vec::new())));
        // In the back nobody watches it type: all of it, no frame per step.
        if !crate::data::foreground::is_watched(window, cx) {
            state.reveal_all(target);
        }
        if state.advance(target, Instant::now()) && !self.paced_wake.replace(true) {
            let wake = self.paced_wake.clone();
            let view = window.current_view();
            window
                .spawn(cx, async move |cx| {
                    cx.background_executor().timer(paced::COMMIT_INTERVAL).await;
                    wake.set(false);
                    cx.update(move |_, cx| cx.notify(view)).ok();
                })
                .detach();
        }
        if *laid_out != state.shown {
            *laid_out = state.shown;
            *blocks = Rc::new(parse(&format!(
                "{}{}",
                &target[..state.shown],
                paced::CARET
            )));
        }
        blocks.clone()
    }

    pub(crate) fn now_ms(&self) -> i64 {
        self.now_ms
    }

    pub(crate) fn mascot_frame(&self) -> bool {
        self.mascot_frame
    }

    fn render_item(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(data) = self.data.clone() else {
            return div().into_any_element();
        };
        if self.float.is_some() {
            return self.float_item(&data, index, window, cx);
        }
        let rows = &data.rows;
        if index == 0 {
            return div().h(px(24.0)).into_any_element();
        }
        let Some(message) = rows.get(index - 1) else {
            // The end: what waits for review, then the bottom room.
            return column(
                self.viewport_width,
                div()
                    .flex()
                    .flex_col()
                    .children(review_strip::review_strips(self, &data, cx))
                    .children(turn_problems::turn_problems(self, cx))
                    .children(project_offer::project_offer(self, cx))
                    .child(div().h(px(40.0))),
            )
            .into_any_element();
        };
        let viewport = self.viewport_width;
        let content = row_element(self, &data, message, window, cx);
        // `dcc-thread-find-focus`: the ring 4px out around the hit's row.
        let ring = cx.theme().colors.ring.opacity(0.55);
        let content = if self.find_focus() == Some(message.id.as_str()) {
            div()
                .debug_selector(|| "thread-find-focus".into())
                .relative()
                .child(content)
                .child(
                    div()
                        .absolute()
                        .top(px(-4.0))
                        .bottom(px(-4.0))
                        .left(px(-4.0))
                        .right(px(-4.0))
                        .rounded(px(8.0))
                        .border_2()
                        .border_color(ring),
                )
                .into_any_element()
        } else {
            content
        };
        column(viewport, content).pb(px(16.0)).into_any_element()
    }
}

/// A row in the conversation's centered column, clear of the trail gutter
/// on the left (and as far from the right, so it centers with the composer).
fn column(viewport: f32, content: impl IntoElement) -> gpui::Div {
    div()
        .w_full()
        .min_w_0()
        .px(px(20.0))
        .when(viewport >= TRAIL_WIDTH, |row| row.px(px(72.0)))
        .child(
            div()
                .mx_auto()
                .w_full()
                .min_w_0()
                .max_w(px(CONTENT_WIDTH))
                .child(content),
        )
}

/// The span to replace so `old` becomes `new`, keeping unchanged rows at
/// both ends measured and the reading position where it is.
fn changed_span(
    old: &[TimelineMessage],
    new: &[TimelineMessage],
) -> (std::ops::Range<usize>, usize) {
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let max_suffix = old.len().min(new.len()) - prefix;
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(max_suffix)
        .take_while(|(a, b)| a == b)
        .count();
    (prefix..old.len() - suffix, new.len() - prefix - suffix)
}

fn row_element(
    view: &ConversationView,
    data: &Conversation,
    message: &TimelineMessage,
    window: &mut Window,
    cx: &mut Context<ConversationView>,
) -> AnyElement {
    match message.role {
        Role::User => match &message.hand_back {
            Some(hand_back) => system_rows::hand_back_row(view, message, hand_back, cx),
            None => user_row::user_row(view, message, window, cx),
        },
        Role::Assistant => assistant_row::assistant_row(view, data, message, window, cx),
        Role::System => match (&message.delegation, &message.test_run) {
            (_, Some(run)) => test_run_card::test_run_card(view, run, window, cx),
            (Some(delegation), _) => {
                delegation_card::delegation_card(view, data, message, delegation, window, cx)
            }
            _ => system_rows::system_row(view, message, cx),
        },
    }
}

/// "há 5 minutos" for a row's stamp, in the app's language.
pub(crate) fn time_ago(
    view: &ConversationView,
    stamp: Option<&str>,
    cx: &gpui::App,
) -> Option<SharedString> {
    let at = time::parse_ms(stamp?)?;
    let english = cx.global::<I18n>().locale() == Locale::En;
    Some(time::distance_to_now(at, view.now_ms(), english).into())
}

/// A conversation without a project, before its first message.
fn no_project_state(cx: &mut Context<ConversationView>) -> AnyElement {
    let colors = cx.theme().colors.clone();
    div()
        .debug_selector(|| "conversation-no-project".into())
        .flex()
        .flex_1()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(4.0))
        .px(px(24.0))
        .text_center()
        .child(
            div()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(colors.foreground)
                .line_height(px(29.0))
                .child(crate::ui::Tracked::new(
                    cx.t("noProject.emptyTitle"),
                    20.0,
                    -0.02,
                )),
        )
        .child(
            div()
                .text_size(px(13.5))
                .line_height(px(21.0))
                .text_color(colors.muted_foreground)
                .child(cx.t("noProject.emptyDescription")),
        )
        .into_any_element()
}

/// `ConversationLaunchState`: a task starts through its composer, so the
/// empty viewport only names it.
fn launch_state(
    start: &crate::data::conversation::ThreadStart,
    cx: &mut Context<ConversationView>,
) -> AnyElement {
    if crate::data::conversations::is_conversation(Some(&start.project_id)) {
        return no_project_state(cx);
    }
    let colors = cx.theme().colors.clone();
    let name = start
        .name
        .clone()
        .map(gpui::SharedString::from)
        .unwrap_or_else(|| cx.t("sidebar.newWorkspace"));
    div()
        .debug_selector(|| "conversation-launch".into())
        .flex()
        .flex_1()
        .items_center()
        .justify_center()
        .px(px(24.0))
        .py(px(40.0))
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .max_w(px(672.0))
                .child(
                    div()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(colors.foreground)
                        .line_height(px(34.0))
                        .child(crate::ui::Tracked::new(
                            cx.t("conversationLaunch.title"),
                            26.0,
                            -0.035,
                        )),
                )
                .child(
                    div()
                        .mt(px(12.0))
                        .max_w(px(576.0))
                        .text_center()
                        .text_size(px(13.0))
                        .line_height(px(24.0))
                        .text_color(colors.muted_foreground)
                        .child(cx.t_with(
                            "conversationLaunch.hint",
                            &crate::i18n::Args::default().with("workspaceName", name.to_string()),
                        )),
                ),
        )
        .into_any_element()
}

impl Render for ConversationView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.viewport_width = f32::from(self.list.viewport_bounds().size.width);
        if self.float.is_none() {
            self.settle_details_beside(cx);
        }
        self.selection.begin_frame();
        #[cfg(test)]
        self.renders.set(self.renders.get() + 1);
        if self.prefill.is_some() && self.composer.read(cx).session.usable() {
            let text = self.prefill.take().unwrap_or_default();
            let composer = self.composer.clone();
            composer.update(cx, |composer, cx| composer.append_text(&text, window, cx));
        }
        self.take_rewound_prompt(window, cx);
        if std::mem::take(&mut self.focus_composer) {
            let handle = gpui::Focusable::focus_handle(self.composer.read(cx).input.read(cx), cx);
            window.focus(&handle, cx);
        }
        if self.float.is_some() {
            return self.float_thread(window, cx);
        }
        let trail = (!self.loading && self.viewport_width >= TRAIL_WIDTH)
            .then(|| self.trail(cx))
            .flatten();
        let scroll_jump = (!self.loading).then(|| self.scroll_jump(cx)).flatten();
        let muted = cx.theme().colors.muted_foreground;
        let entity = cx.entity();
        let empty = self.data.as_ref().is_none_or(|data| data.rows.is_empty());
        let launch = self
            .data
            .as_ref()
            .filter(|data| data.rows.is_empty())
            .and_then(|data| data.start.as_ref());
        let body = if let (false, Some(start)) = (self.loading, launch) {
            launch_state(start, cx)
        } else if self.loading || empty {
            let note = if self.loading {
                Some(cx.t("conversation.loading.title"))
            } else {
                None
            };
            div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .text_size(px(13.0))
                .text_color(muted)
                .children(note)
                .into_any_element()
        } else {
            let selection = self.selection.clone();
            list(self.list.clone(), move |index, window, cx| {
                crate::markdown::selection::within(&selection, || {
                    entity.update(cx, |view, cx| view.render_item(index, window, cx))
                })
            })
            .size_full()
            .into_any_element()
        };
        let thread = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::select_press))
                    .on_mouse_down(MouseButton::Right, cx.listener(Self::select_menu))
                    .on_mouse_move(cx.listener(Self::select_drag))
                    .on_mouse_up(MouseButton::Left, cx.listener(Self::select_release))
                    .on_mouse_up_out(MouseButton::Left, cx.listener(Self::select_release))
                    .on_scroll_wheel(cx.listener(|view, _, _, cx| view.hide_selection_bar(cx)))
                    .child(body)
                    .children(self.copy_menu(cx))
                    .children(self.selection_bar(cx))
                    .children(self.image_viewer(window, cx))
                    .children(self.proof_dialog(cx))
                    .children(trail)
                    .children(scroll_jump)
                    .when(!self.loading && !empty, |area| {
                        area.child(ListScrollbar::new(
                            "conversation-scrollbar",
                            self.list.clone(),
                            self.scrolled_at,
                        ))
                    })
                    .children(self.computer_preview.clone()),
            )
            .children(permission_panel::permission_panel(self, cx))
            .when(self.task_id.is_some(), |area| {
                area.child(self.composer.clone())
            })
            .into_any_element();
        div()
            .id("conversation")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::selection_bar_key))
            .on_action(
                cx.listener(|view, _: &crate::app::menus::EditCopy, _, cx| view.copy_selection(cx)),
            )
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .size_full()
            .when(self.task_id.is_some(), |area| {
                area.child(header::header(self, cx))
            })
            .children(self.origin_strip(cx))
            .children(self.find_bar(cx))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .map(|stage| {
                        if self.details_beside {
                            stage.child(thread).child(self.details_card(cx))
                        } else {
                            stage.child(self.with_side_panel(thread, self.viewport_width, cx))
                        }
                    })
                    .child(self.stage_probe(cx)),
            )
            .children(self.close_session_dialog(cx))
            .children(self.rewind_dialog(cx))
            .into_any_element()
    }
}
