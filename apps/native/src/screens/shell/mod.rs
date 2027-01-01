//! The window's frame: sidebar, resize separator and main area
//! (`App.tsx` root `<main>`). Owns the layout and follows the OS theme.

mod agent_wake;
mod agents;
mod agents_menu_actions;
mod annotation;
mod appshot;
mod bootstrap;
mod browser;
mod browser_agents;
mod browser_kept;
mod browser_notices;
mod browser_opens;
mod cached;
mod check_in;
mod cli_updates;
mod cli_updates_machines;
mod computer;
mod conversations;
mod deliver_auto;
mod delivery;
#[cfg(target_os = "macos")]
mod device;
mod editor;
mod feedback;
mod floating_terminal;
mod help;
mod history;
pub mod layout;
mod menu_bar;
mod merge;
mod notes;
mod onboarding;
mod palette;
mod places;
mod pr_watch;
pub(crate) mod quick_open;
mod regions;
mod review_auto_send;
mod review_requests;
mod review_resume;
mod review_trigger;
mod reviewer_in_task;
mod room_delivery;
mod room_notices;
#[cfg(test)]
mod room_notices_tests;
mod routines;
mod rules_check;
mod session_search;
mod settings;
mod shipped;
mod sidebar_events;
mod skills;
mod reply_clock;
#[cfg(test)]
mod stage_cover_tests;
mod terminal;
#[cfg(test)]
mod browser_kept_tests;
#[cfg(test)]
mod tests;
mod task_face;
mod task_projects;
mod thread_reply;
mod usage;

use std::path::PathBuf;

use dcc_core::domain::delegation::DelegationStatus;

use gpui::{
    Context, DragMoveEvent, Entity, MouseUpEvent, Pixels, Subscription, Window, div, prelude::*, px,
};

use crate::prefs::{self, Prefs};
use crate::screens::code_column::{CodeColumn, CodeColumnEvent, CodeColumnTab};
use crate::screens::conversation::ConversationView;
use crate::screens::new_task::{NewTaskEvent, NewTaskView};
use crate::screens::open_project::{OpenProjectDialog, OpenProjectEvent, OpenRequest};
use crate::screens::sidebar::{Area, NavPage, Sidebar};
use crate::screens::stage::{Stage, StageEvent};
use crate::theme::{ActiveTheme, Theme};
use crate::ui::{ResizeHandle, Toaster};
use layout::ShellLayout;
use regions::{MainRegion, SidebarRegion};

/// What the main area shows (`globalSurface`, else the selected task).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Conversation,
    NewTask,
    /// A DCC agent's page (`globalSurface: "agent"`).
    Agent,
    /// "Pull Requests" (`globalSurface: "pullRequests"`).
    PullRequests,
    /// "Anotações": the notes, one written beside the list.
    Notes,
    /// Skills and rules, of a project's task.
    Skills,
    /// A page beside the rail: Máquinas, Provedores or Conectores.
    Place(crate::screens::settings::SectionId),
}

gpui::actions!(
    dcc_shell,
    [
        /// ⌘⇧E: the code column on "Arquivos", or closed when it shows them.
        ToggleCodeFiles,
        /// ⌘⇧G: the same for "Mudanças".
        ToggleCodeChanges,
        /// ⌘⇧H: the same for "Histórico".
        ToggleCodeHistory,
        /// ⌘J: the terminal dock (`isToggleTerminalShortcut`).
        ToggleTerminal,
        /// ⌘⌥T: the floating terminal, which belongs to no task.
        ToggleFloatingTerminal,
        /// ⌥⌘N: a conversation without a project, from anywhere.
        NewConversation,
        /// ⌘⇧N, and the composer's bulb: a note from the task on screen.
        CaptureNote,
        /// ⌘1…⌘8: the rail's places, in its order.
        GoTasks,
        GoPullRequests,
        GoAgents,
        GoNotes,
        GoMachines,
        GoProviders,
        GoConnectors,
        GoSkills
    ]
);

/// The shell's own shortcuts (`isCodeColumnShortcut`, `isInspectorGitModeShortcut`).
pub fn bind_keys(cx: &mut gpui::App) {
    cx.bind_keys([
        gpui::KeyBinding::new("cmd-shift-e", ToggleCodeFiles, None),
        gpui::KeyBinding::new("cmd-shift-g", ToggleCodeChanges, None),
        gpui::KeyBinding::new("cmd-shift-h", ToggleCodeHistory, None),
        gpui::KeyBinding::new("cmd-j", ToggleTerminal, None),
        gpui::KeyBinding::new("cmd-alt-t", ToggleFloatingTerminal, None),
        gpui::KeyBinding::new("cmd-alt-n", NewConversation, None),
        gpui::KeyBinding::new("cmd-shift-n", CaptureNote, None),
        gpui::KeyBinding::new("cmd-1", GoTasks, None),
        gpui::KeyBinding::new("cmd-2", GoPullRequests, None),
        gpui::KeyBinding::new("cmd-3", GoAgents, None),
        gpui::KeyBinding::new("cmd-4", GoNotes, None),
        gpui::KeyBinding::new("cmd-5", GoMachines, None),
        gpui::KeyBinding::new("cmd-6", GoProviders, None),
        gpui::KeyBinding::new("cmd-7", GoConnectors, None),
        gpui::KeyBinding::new("cmd-8", GoSkills, None),
    ]);
    editor::bind_keys(cx);
    quick_open::bind_keys(cx);
    palette::bind_keys(cx);
}

/// Drag payload of the sidebar separator.
#[derive(Clone, Copy)]
struct SidebarResize;

pub struct Shell {
    layout: ShellLayout,
    prefs: Prefs,
    prefs_path: PathBuf,
    sidebar: Entity<Sidebar>,
    conversation: Entity<ConversationView>,
    new_task: Entity<NewTaskView>,
    code_column: Entity<CodeColumn>,
    /// The stage over the conversation (a change's diff, …).
    stage: Entity<Stage>,
    /// The task's checkout the stage's content belongs to.
    stage_root: Option<String>,
    /// Holds the focus when no field does, so the shell's shortcuts still
    /// reach it (with nothing focused GPUI only asks the window's root).
    focus: gpui::FocusHandle,
    pub(crate) surface: Surface,
    /// The task the desktop just created: its composer takes the focus.
    focus_on_open: Option<String>,
    /// "Provedor atual" on the no-task screen, read when it shows.
    bootstrap_provider: Option<(String, Option<String>)>,
    /// "Abrir projeto", while open.
    open_project: Option<(Entity<OpenProjectDialog>, Subscription)>,
    /// The agent's page, once one was opened.
    agent_page: Option<agents::OpenAgentPage>,
    /// The pull requests hub, once opened.
    pr_hub: Option<agents::OpenPrHub>,
    /// The merge conflict resolver, while open.
    merge: Option<(Entity<crate::screens::merge::MergeResolver>, Subscription)>,
    /// "Enviar trecho ao agente", while open.
    annotation: Option<(
        Entity<crate::screens::annotation::card::AnnotationCard>,
        Subscription,
    )>,
    _appearance: Subscription,
    /// Background reads pause while the window is behind (`data::foreground`).
    _activation: Subscription,
    _sidebar_events: Subscription,
    _sidebar_data: Subscription,
    _new_task_events: Subscription,
    _conversation_events: Subscription,
    _code_column_events: Subscription,
    _conversation_root: Subscription,
    _stage_events: Subscription,
    /// "Sessões passadas", while open.
    session_search: Option<session_search::OpenSearch>,
    /// Settings, while open.
    settings: Option<settings::OpenSettings>,
    /// The page beside the rail last opened (Máquinas, Provedores, Conectores).
    place: Option<places::OpenPlace>,
    /// Skills, while open.
    skills: Option<skills::OpenSkills>,
    /// A request waiting for its task's composer (`skills`).
    ask_when_shown: Option<(String, String)>,
    /// "Feedback DCC", while open.
    feedback: Option<feedback::OpenFeedback>,
    /// The first-run guide, while open.
    onboarding: Option<onboarding::OpenOnboarding>,
    /// The rooms' notices (`room_notices`).
    room_notices: room_notices::RoomNotices,
    /// The project notes and their balloons.
    notes: Entity<crate::screens::notes::NotesWorkspace>,
    notes_page: Entity<crate::screens::notes::NotesPage>,
    _notes: Vec<Subscription>,
    /// "DCC Usage", while open.
    usage: Option<usage::OpenUsage>,
    /// The command palette (⌘K), while open.
    palette: Option<palette::OpenPalette>,
    /// "Abrir arquivo" (⌘P) or "Buscar no workspace" (⌘⇧F), while open.
    file_finder: Option<quick_open::FileFinder>,
    /// "Ajuda" and "Atalhos de teclado", while open.
    help: Option<help::OpenHelp>,
    shortcuts_open: bool,
    /// The Browser beside the conversation (screen 8).
    browser: browser::BrowserState,
    /// The iOS Simulator beside the conversation.
    #[cfg(target_os = "macos")]
    device: Option<device::OpenDevice>,
    /// The agents' requests to open it, and the card asking for them.
    browser_approvals: Entity<crate::screens::browser::approval::BrowserApprovals>,
    /// "Atualização dos agentes", top right while a CLI has a newer release.
    cli_updates: Entity<cli_updates::CliUpdates>,
    _pr_watch: (Entity<pr_watch::PrWatch>, gpui::Subscription),
    _routines: Entity<routines::RoutineClock>,
    _replies: Entity<reply_clock::ReplyClock>,
    /// The merged tasks to tell their agents about (`shipped`).
    shipped: shipped::ShippedWatch,
    deliver: deliver_auto::DeliverWatch,
    /// Pull requests opened for tasks asked in a Slack thread (`thread_reply`).
    thread_replies: thread_reply::ThreadReplies,
    rules: rules_check::RulesWatch,
    /// Whose searches of pull requests these are, from the latest one.
    pr_viewer: Option<String>,
    /// The reviews cut short by the last quit were started again.
    reviews_resumed: bool,
    /// The review being started now is one of those (`review_resume`).
    resuming_review: bool,
    _browser_approvals: [Subscription; 2],
    /// The agents' computer-use requests (screen 8d).
    computer_approvals: Entity<crate::screens::computer_use::approval::ComputerApprovals>,
    _computer: [Subscription; 4],
    /// The terminal dock under the conversation (screen 7).
    pub(crate) terminal: Entity<crate::screens::terminal::TerminalDock>,
    _terminal_events: Subscription,
    _terminal_counts: Subscription,
    /// The terminal that belongs to no task, over every screen.
    pub(crate) floating_terminal: Entity<crate::screens::terminal::TerminalDock>,
    _floating_events: Subscription,
    /// The conversation header's delivery and its dialogs.
    delivery: delivery::DeliveryLink,
}

impl Shell {
    pub fn new(
        prefs: Prefs,
        prefs_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let activation = cx.observe_window_activation(window, |shell, window, cx| {
            let active = window.is_window_active();
            cx.set_global(crate::data::foreground::Foreground(active));
            // Loops stop in the back and start again in front, cached views
            // included.
            window.refresh();
            if active {
                shell
                    .code_column
                    .update(cx, |column, cx| column.read_now(cx));
                shell.room_notice_returned(window, cx);
            }
        });
        let appearance = cx.observe_window_appearance(window, |_, window, cx| {
            // Every view repaints, cached ones included.
            if Theme::sync_with_window(window, cx) {
                window.refresh();
            }
        });
        let sidebar = cx.new(|cx| {
            Sidebar::new(
                prefs.sidebar_collapsed,
                prefs.waiting_open,
                prefs.completed_open,
                prefs::native_file("seen-results.json"),
                cx,
            )
        });
        let sidebar_events = cx.subscribe_in(&sidebar, window, Self::on_sidebar_event);
        let conversation = cx.new(|cx| ConversationView::new(window, cx));
        let new_task = cx.new(|_| NewTaskView::new());
        // The new-task screen lists the projects the sidebar loads.
        let sidebar_data = cx.observe(&sidebar, |this, sidebar, cx| {
            let sidebar = sidebar.read(cx);
            let (projects, linked) = (
                sidebar.projects().to_vec(),
                sidebar.linked_folders().clone(),
            );
            if sidebar.has_open_task() == Some(false) && this.bootstrap_provider.is_none() {
                this.bootstrap_provider = bootstrap::current_provider();
            }
            this.new_task.update(cx, |new_task, cx| {
                new_task.set_projects(&projects, &linked, cx)
            });
            this.sync_projects(cx);
            this.sync_session_agents(cx);
            this.sync_task_face(cx);
            // What the server wrote (`agent_clock`): its runs, a routine to announce.
            if cx.has_global::<crate::data::agent_triggers::AgentTriggers>()
                && cx.update_global::<crate::data::agent_triggers::AgentTriggers, _>(
                    |triggers, _| triggers.refresh(),
                )
            {
                this.announce_routine_runs(cx);
            }
            this.watch_rooms(cx);
            // A task whose pull request just merged (`shipped`).
            this.shipped_seen(cx);
            // A turn that ended, checked against the project's rules
            // (`rules_check`) before its delivery may go.
            this.rules_due(cx);
            // A task of an agent's ready to be sent (`deliver_auto`).
            this.deliver_due(cx);
            // A pull request opened for a task asked in a Slack thread.
            this.reply_in_threads(cx);
            // A review the last quit cut short (`review_resume`).
            this.resume_reviews(cx);
        });
        conversation.update(cx, |view, _| view.sidebar = Some(sidebar.downgrade()));
        let new_task_events = cx.subscribe_in(&new_task, window, Self::on_new_task_event);
        let conversation_events =
            cx.subscribe_in(&conversation, window, Self::on_conversation_event);
        let code_column = cx.new(|cx| {
            let mut column = CodeColumn::new(prefs.code_column_tab, cx);
            column.sidebar = Some(sidebar.downgrade());
            column
        });
        let code_column_events = cx.subscribe_in(&code_column, window, Self::on_code_column_event);
        let delivery = delivery::link(&code_column, &conversation, window, cx);
        let stage = cx.new(Stage::new);
        let stage_events = cx.subscribe_in(&stage, window, Self::on_stage_event);
        // A file link in the conversation opens on the stage.
        let links = cx.entity().downgrade();
        cx.set_global(crate::markdown::LinkHandler(std::rc::Rc::new(
            move |target, window, cx| {
                // A page opens in the browser from any window.
                if !target.starts_with("http") && crate::app::float_chat::leave(window, cx) {
                    return;
                }
                let _ = links.update(cx, |shell, cx| shell.open_link(target, window, cx));
            },
        )));
        // "Executar" on a command in the conversation: the task's terminal.
        let terminal_runner = cx.entity().downgrade();
        cx.set_global(crate::markdown::CommandRunner(std::rc::Rc::new(
            move |command, window, cx| {
                // The dock is on the main window's task, not the floating one's.
                if crate::app::float_chat::leave(window, cx) {
                    return;
                }
                let _ = terminal_runner.update(cx, |shell, cx| {
                    shell
                        .terminal
                        .update(cx, |dock, cx| dock.run_command(command, window, cx))
                });
            },
        )));
        // "Abrir no palco" on a reply's diagram.
        let diagrams = stage.downgrade();
        cx.set_global(crate::markdown::mermaid::DiagramOpener(std::rc::Rc::new(
            move |source, window, cx| {
                if crate::app::float_chat::leave(window, cx) {
                    return;
                }
                let _ = diagrams.update(cx, |stage, cx| stage.open_diagram(source, window, cx));
            },
        )));
        // "Visualizar" on a reply's HTML block.
        let pages = stage.downgrade();
        cx.set_global(crate::markdown::html_preview::HtmlOpener(std::rc::Rc::new(
            move |source, window, cx| {
                if crate::app::float_chat::leave(window, cx) {
                    return;
                }
                let _ = pages.update(cx, |stage, cx| stage.open_html_block(source, window, cx));
            },
        )));
        // The column follows the open task's checkout.
        let conversation_root = cx.observe(&conversation, |this, conversation, cx| {
            let view = conversation.read(cx);
            let place = terminal::place_of(view, cx);
            let root = view.workspace_path();
            // The task itself, also when its folder is on another machine.
            let remote_task = view.task_id().map(str::to_string);
            let session = view.shown_session();
            let waiting = view
                .data()
                .map(crate::screens::code_column::reviewables)
                .unwrap_or_default();
            let (running, pending) = view.data().map_or((false, 0), |data| {
                let pending = data
                    .delegations
                    .values()
                    .filter(|record| record.status == DelegationStatus::ReviewPending)
                    .count();
                (data.running, pending)
            });
            // Another task: the stage starts empty; the agent's turn marks the Chat tab.
            if root != this.stage_root {
                this.stage_root = root.clone();
                this.stage.update(cx, |stage, cx| stage.clear(cx));
                this.merge = None;
                // Another checkout: Quick Open, the search and the palette close.
                this.file_finder = None;
                this.palette = None;
                this.code_column
                    .update(cx, |column, cx| column.set_open_diff(None, cx));
            }
            this.stage.update(cx, |stage, cx| {
                stage.remote_task = remote_task.clone();
                stage.set_agent_working(running, cx)
            });
            this.sync_task_face(cx);
            let task_id = place.as_ref().map(|place| place.workspace_id.clone());
            this.browser_task_changed(task_id.as_deref(), cx);
            #[cfg(target_os = "macos")]
            this.device_task_changed(cx);
            let without_project = this.conversation_open(cx);
            this.code_column.update(cx, |column, cx| {
                column.set_without_project(without_project, cx);
                column.set_root(root, cx);
                column.set_reviews(session, waiting, cx);
                column.set_conversation_state(running, pending, cx);
            });
            this.sync_projects(cx);
        });
        let (browser_approvals, approval_subscriptions) =
            browser_opens::new_approvals(&sidebar, &conversation, window, cx);
        let computer_titles = browser_opens::conversation_titles(&sidebar, &conversation);
        let computer_approvals = cx.new(|cx| {
            let api = if cfg!(test) {
                None
            } else {
                crate::data::desktop_api::DesktopApi::load()
            };
            crate::screens::computer_use::approval::ComputerApprovals::new(api, computer_titles, cx)
        });
        let cursor_titles = browser_opens::conversation_titles(&sidebar, &conversation);
        let computer_subscriptions = computer::link(
            &computer_approvals,
            &conversation,
            cursor_titles,
            window,
            cx,
        );
        browser::trim_cache_daily(cx);
        browser_kept::close_idle_regularly(cx);
        #[cfg(target_os = "macos")]
        device::serve_agents(window, cx);
        crate::data::lsp::mcp::serve_agents(cx);
        let (terminal, terminal_events) = terminal::new_dock(&prefs, window, cx);
        let terminal_counts = terminal::follow_terminals(&terminal, cx);
        let (floating_terminal, floating_events) = floating_terminal::new_floating(window, cx);
        let (notes, notes_follow) = Self::new_notes(&sidebar, &conversation, window, cx);
        let notes_page = cx.new(|cx| crate::screens::notes::NotesPage::new(notes.clone(), cx));
        cx.defer_in(window, |shell: &mut Self, window, cx| {
            if shell.onboarding_on_start() {
                shell.open_onboarding(window, cx);
            }
        });
        Self {
            onboarding: None,
            room_notices: room_notices::RoomNotices::new(window.window_handle()),
            cli_updates: cx.new(cli_updates::CliUpdates::new),
            _pr_watch: {
                let sidebar = sidebar.clone();
                let watch = cx.new(|cx| pr_watch::PrWatch::new(sidebar, cx));
                // News may wake the Reviewer (its trigger, `review_trigger`).
                let news = cx.subscribe(&watch, |shell, _, event: &pr_watch::PrNewsArrived, cx| {
                    if event.viewer.is_some() {
                        shell.pr_viewer.clone_from(&event.viewer);
                    }
                    shell.pr_news_arrived(&event.news, cx);
                    shell.check_in_arrived(event, cx);
                    // The same pass looks at the merged tasks still waiting
                    // for their deployment.
                    shell.shipped_due(cx);
                });
                (watch, news)
            },
            _routines: routines::start(cx),
            _replies: reply_clock::start(cx),
            shipped: shipped::ShippedWatch::new(),
            deliver: deliver_auto::DeliverWatch::default(),
            thread_replies: thread_reply::ThreadReplies::default(),
            rules: rules_check::RulesWatch::default(),
            pr_viewer: None,
            reviews_resumed: false,
            resuming_review: false,
            notes,
            notes_page,
            _notes: notes_follow,
            delivery,
            browser: browser::BrowserState::new(),
            #[cfg(target_os = "macos")]
            device: None,
            browser_approvals,
            _browser_approvals: approval_subscriptions,
            computer_approvals,
            _computer: computer_subscriptions,
            session_search: None,
            help: None,
            shortcuts_open: false,
            file_finder: None,
            palette: None,
            usage: None,
            feedback: None,
            skills: None,
            ask_when_shown: None,
            settings: None,
            place: None,
            terminal,
            _terminal_events: terminal_events,
            _terminal_counts: terminal_counts,
            floating_terminal,
            _floating_events: floating_events,
            layout: ShellLayout::new(prefs.sidebar_width, prefs.sidebar_collapsed),
            prefs,
            prefs_path,
            sidebar,
            conversation,
            new_task,
            code_column,
            stage,
            stage_root: None,
            focus: cx.focus_handle(),
            surface: Surface::Conversation,
            focus_on_open: None,
            open_project: None,
            agent_page: None,
            pr_hub: None,
            merge: None,
            annotation: None,
            bootstrap_provider: None,
            _appearance: appearance,
            _activation: activation,
            _sidebar_events: sidebar_events,
            _sidebar_data: sidebar_data,
            _new_task_events: new_task_events,
            _conversation_events: conversation_events,
            _code_column_events: code_column_events,
            _conversation_root: conversation_root,
            _stage_events: stage_events,
        }
    }

    /// `handleLinkClick`: a file of the task opens on the stage at its line;
    /// another local file opens with the system; web links in the browser.
    fn open_link(&mut self, target: &str, window: &mut Window, cx: &mut Context<Self>) {
        use dcc_core::domain::file_reference::{is_local_file_href, parse_file_reference};
        // `@Agente` in a message: that agent's conversation.
        if let Some(agent_id) = crate::data::team::agent_of_link(target) {
            return self.open_agent_room(agent_id.to_string(), window, cx);
        }
        let root = self.stage_root.clone();
        if let Some(reference) = root
            .as_deref()
            .and_then(|root| parse_file_reference(target, root))
        {
            let root = root.unwrap_or_default();
            let path = reference.path.clone();
            self.code_column.update(cx, |column, cx| {
                column.set_open_diff(None, cx);
                column.reveal(Some(path), cx);
            });
            self.stage.update(cx, |stage, cx| {
                stage.open_file(root, reference.path, reference.line, window, cx)
            });
            return;
        }
        if is_local_file_href(target) {
            let path = target.trim().trim_start_matches("file://");
            cx.open_with_system(std::path::Path::new(path));
            return;
        }
        if target.starts_with("http://")
            || target.starts_with("https://")
            || target.starts_with("mailto:")
        {
            cx.open_url(target);
        }
    }

    /// The stage's content closed: back to "Mudanças" when it came from there.
    fn on_stage_event(
        &mut self,
        _: &Entity<Stage>,
        event: &StageEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            StageEvent::Annotate(request) => {
                let root = self.stage.read(cx).content_root().map(str::to_string);
                self.open_annotation(request.clone(), root, true, window, cx)
            }
            StageEvent::ThreadToAgent {
                annotation,
                instruction,
                send,
            } => self.thread_to_agent(annotation, instruction, *send, window, cx),
            StageEvent::OpenSession(session) => {
                let session = session.clone();
                self.conversation.update(cx, |conversation, cx| {
                    conversation.open_session(session, cx)
                });
            }
            StageEvent::Commit(event) => self.on_commit_event(event, window, cx),
            StageEvent::Blame(event) => self.on_blame_event(event, window, cx),
            StageEvent::Closed { to_changes } => {
                self.code_column.update(cx, |column, cx| {
                    column.set_open_diff(None, cx);
                    column.reveal(None, cx);
                });
                if *to_changes {
                    self.set_code_column(true, Some(CodeColumnTab::Changes), cx);
                }
            }
        }
    }

    /// `openSessionTab(tab)`: the stage's Session tab, in front.
    pub(super) fn open_session_tab(
        &mut self,
        tab: Option<crate::screens::session_panel::SessionTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let conversation = self.conversation.clone();
        self.stage.update(cx, |stage, cx| {
            stage.open_session(conversation, tab, window, cx)
        });
        cx.notify();
    }

    /// `handleReviewDelegation`: "Mudanças" opens on the delegation's review;
    /// from a file chip, that file's diff opens on the stage too.
    fn on_conversation_event(
        &mut self,
        _: &Entity<ConversationView>,
        event: &crate::screens::conversation::ConversationEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            crate::screens::conversation::ConversationEvent::OpenInEditor(editor) => {
                self.open_in_editor(editor, cx)
            }
            crate::screens::conversation::ConversationEvent::OpenSessionSearch => {
                self.open_session_search(window, cx)
            }
            crate::screens::conversation::ConversationEvent::OpenAgentRoom { agent_id } => {
                self.open_agent_room(agent_id.clone(), window, cx)
            }
            crate::screens::conversation::ConversationEvent::OpenIssue(url) => {
                self.open_pull_requests(window, cx);
                if let Some((hub, ..)) = &self.pr_hub {
                    let url = url.clone();
                    hub.update(cx, |hub, cx| hub.open_issue(url, window, cx));
                }
            }
            crate::screens::conversation::ConversationEvent::ToggleDevice => {
                #[cfg(target_os = "macos")]
                self.toggle_device(window, cx);
            }
            crate::screens::conversation::ConversationEvent::ToggleFiles => {
                self.set_code_column(!self.prefs.code_column_open, None, cx)
            }
            // `handleOpenBrowser`: closes an open one, else opens.
            crate::screens::conversation::ConversationEvent::ToggleBrowser => {
                if self.browser_open() {
                    if let Some(open) = self.browser.open.as_ref() {
                        let surface = open.surface.clone();
                        surface.update(cx, |surface, cx| surface.close(cx));
                    }
                } else {
                    self.open_browser(None, window, cx);
                }
            }
            crate::screens::conversation::ConversationEvent::ShowProblems { root, path, line } => {
                let (root, path, line) = (root.clone(), path.clone(), *line);
                self.stage.update(cx, |stage, cx| {
                    stage.show_problems_at(root, path, line, window, cx)
                });
            }
            // A machine task's address opens in the machine's own browser.
            crate::screens::conversation::ConversationEvent::OpenBrowserAt(url) => {
                self.open_browser(Some(url.clone()), window, cx)
            }
            crate::screens::conversation::ConversationEvent::SeeChanges => {
                self.set_code_column(true, Some(CodeColumnTab::Changes), cx)
            }
            // `openPreferredTerminal`: the worktree, else the project.
            crate::screens::conversation::ConversationEvent::OpenTerminal => {
                self.terminal.update(cx, |dock, cx| {
                    dock.show(crate::screens::terminal::ScopeKind::Worktree, window, cx)
                });
            }
            crate::screens::conversation::ConversationEvent::ReviewDelegation { id, path } => {
                self.set_code_column(true, Some(CodeColumnTab::Changes), cx);
                let request = self.code_column.update(cx, |column, cx| {
                    column.review_delegation(id, cx);
                    path.as_deref()
                        .and_then(|path| column.delegation_file_request(id, path))
                });
                if let Some(request) = request {
                    let open = Some((request.scope.clone(), request.path.clone()));
                    self.code_column.update(cx, |column, cx| {
                        column.set_open_diff(open, cx);
                        column.reveal(None, cx);
                    });
                    self.stage
                        .update(cx, |stage, cx| stage.open_diff(request, window, cx));
                }
            }
        }
    }

    fn on_code_column_event(
        &mut self,
        _: &Entity<CodeColumn>,
        event: &CodeColumnEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            // A file picked in the tree opens on the stage, marked in the tree.
            CodeColumnEvent::OpenFile(path) => {
                let path = path.clone();
                self.code_column.update(cx, |column, cx| {
                    column.set_open_diff(None, cx);
                    column.reveal(Some(path.clone()), cx);
                });
                if let Some(root) = self.code_column.read(cx).root.clone() {
                    self.stage.update(cx, |stage, cx| {
                        stage.open_file(root, path, None, window, cx)
                    });
                }
            }
            CodeColumnEvent::OpenQuickOpen => self.open_quick_open(window, cx),
            CodeColumnEvent::Annotate(request) => {
                let root = self.code_column.read(cx).root.clone();
                self.open_annotation(request.clone(), root, false, window, cx)
            }
            CodeColumnEvent::OpenMergeResolver(request) => {
                self.open_merge_resolver(request.clone(), cx)
            }
            CodeColumnEvent::TaskMerged(task) => self.shipped_merged(task.clone(), cx),
            CodeColumnEvent::OpenDiff(request) => {
                let open = Some((request.scope.clone(), request.path.clone()));
                self.code_column.update(cx, |column, cx| {
                    column.set_open_diff(open, cx);
                    column.reveal(None, cx);
                });
                let request = request.clone();
                self.stage
                    .update(cx, |stage, cx| stage.open_diff(request, window, cx));
            }
            CodeColumnEvent::Mention(path) => {
                // Mentioning a file is writing to the agent: the Chat comes forward.
                self.stage.update(cx, |stage, cx| stage.show_chat(cx));
                let composer = self.conversation.read(cx).composer.clone();
                let root = self.code_column.read(cx).root.clone();
                let path = self.agent_path(root.as_deref(), path, cx);
                composer.update(cx, |composer, cx| composer.mention_file(&path, window, cx));
            }
            CodeColumnEvent::AskAgent { prompt, delivered } => {
                let composer = self.conversation.read(cx).composer.clone();
                let prompt = self.ask_in_project(prompt, cx);
                let sent =
                    composer.update(cx, |composer, cx| composer.append_text(&prompt, window, cx));
                if sent {
                    crate::ui::Toaster::success(delivered.clone(), cx);
                }
            }
            CodeColumnEvent::OpenSession(session) => {
                let session = session.clone();
                self.conversation.update(cx, |conversation, cx| {
                    conversation.open_session(session, cx)
                });
            }
            CodeColumnEvent::Close => self.set_code_column(false, None, cx),
            CodeColumnEvent::ReviewChanges => self.review_changes(cx),
            CodeColumnEvent::TabChanged(tab) => self.set_code_column(true, Some(*tab), cx),
            CodeColumnEvent::OpenCommit { root, sha } => {
                let (root, sha) = (root.clone(), sha.clone());
                self.stage
                    .update(cx, |stage, cx| stage.open_commit(root, sha, window, cx));
            }
            CodeColumnEvent::OpenTask(task_id) => {
                let task_id = task_id.clone();
                self.conversation
                    .update(cx, |conversation, cx| conversation.open(&task_id, None, cx));
                self.show(Surface::Conversation, cx);
            }
        }
    }

    /// `setCodeColumnOpen` / `setCodeColumnTab`, kept with the layout.
    fn set_code_column(&mut self, open: bool, tab: Option<CodeColumnTab>, cx: &mut Context<Self>) {
        // Opening or closing alone keeps what the column shows (a task with
        // nothing to deliver shows its files, `empty_task`).
        if let Some(tab) = tab {
            self.code_column
                .update(cx, |column, cx| column.set_tab(tab, cx));
        }
        let tab = tab.unwrap_or(self.prefs.code_column_tab);
        if self.prefs.code_column_open != open || self.prefs.code_column_tab != tab {
            self.prefs.code_column_open = open;
            self.prefs.code_column_tab = tab;
            if let Err(error) = self.prefs.save(&self.prefs_path) {
                eprintln!("[dcc-native] could not save the layout: {error}");
            }
        }
        cx.notify();
    }

    /// `toggleCodeColumnTab`: shows one list, or closes when it already shows.
    fn toggle_code_column(&mut self, tab: CodeColumnTab, cx: &mut Context<Self>) {
        // Without a project only the files show, and the tab kept for tasks
        // stays as it was.
        if self.conversation_open(cx) {
            if tab == CodeColumnTab::Files {
                self.set_code_column(!self.prefs.code_column_open, None, cx);
            }
            return;
        }
        if tab == CodeColumnTab::Changes {
            crate::data::ux_metrics::record("diff_discovered");
        }
        if self.prefs.code_column_open && self.prefs.code_column_tab == tab {
            self.set_code_column(false, None, cx);
        } else {
            self.set_code_column(true, Some(tab), cx);
        }
    }

    fn show(&mut self, surface: Surface, cx: &mut Context<Self>) {
        self.surface = surface;
        // The base of each project comes ahead of the task picked next.
        if surface == Surface::NewTask && !cfg!(test) {
            self.new_task.update(cx, |new_task, cx| {
                new_task.fetch_bases(cx);
                new_task.load_machines(cx);
            });
        }
        self.notes_follow_surface(cx);
        crate::ui::Toaster::lift(matches!(surface, Surface::Notes | Surface::Skills), cx);
        let page = match surface {
            Surface::NewTask => Some(NavPage::NewTask),
            Surface::PullRequests => Some(NavPage::PullRequests),
            Surface::Agent => Some(NavPage::Agents),
            Surface::Notes => Some(NavPage::Notes),
            Surface::Skills => Some(NavPage::Skills),
            Surface::Place(section) => Some(NavPage::Place(section)),
            _ => None,
        };
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.set_current_page(page, cx));
        cx.notify();
    }

    fn on_new_task_event(
        &mut self,
        _: &Entity<NewTaskView>,
        event: &NewTaskEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            NewTaskEvent::Created(task_id) => self.open_created(task_id.clone(), cx),
            NewTaskEvent::RemoveProject { machine, project } => {
                self.sidebar.update(cx, |sidebar, cx| {
                    sidebar.open_remove_project(project, machine.clone(), cx)
                })
            }
            NewTaskEvent::OpenProject { multi, worktree } => {
                // `setGlobalSurface(null)` first, as the desktop.
                self.show(Surface::Conversation, cx);
                self.open_project_dialog(
                    // "Abrir outro projeto…" opens protected; "vários" keeps the
                    // screen's choice.
                    OpenRequest {
                        multi: *multi,
                        worktree: !*multi || *worktree,
                        pick_folder: !*multi,
                        ..OpenRequest::default()
                    },
                    window,
                    cx,
                );
            }
        }
    }

    /// The no-task screen's "Abrir projeto" and "Clone from URL".
    fn open_from_bootstrap(&mut self, clone: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mode = if clone {
            crate::screens::open_project::DialogMode::Clone
        } else {
            crate::screens::open_project::DialogMode::Open
        };
        self.open_project_dialog(
            OpenRequest {
                mode,
                worktree: true,
                ..OpenRequest::default()
            },
            window,
            cx,
        );
    }

    /// `globalSurface === null && selectedLocalWorkspacePath && codeColumnOpen`.
    fn code_column_shown(&self, cx: &gpui::App) -> bool {
        self.prefs.code_column_open
            && self.merge.is_none()
            && self.surface == Surface::Conversation
            // Also a task on another machine: its tree is read there.
            && self.code_column.read(cx).root.is_some()
    }

    /// A task the desktop just created opens once the list has it.
    fn open_created(&mut self, task_id: String, cx: &mut Context<Self>) {
        self.focus_on_open = Some(task_id.clone());
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.open_when_listed(task_id, cx));
    }

    /// "Abrir projeto…" from an issue outside the projects: the dialog,
    /// straight to the folder picker.
    pub(super) fn open_project_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Surface::Conversation, cx);
        self.open_project_dialog(
            OpenRequest {
                worktree: true,
                pick_folder: true,
                ..OpenRequest::default()
            },
            window,
            cx,
        );
    }

    fn open_project_dialog(
        &mut self,
        request: OpenRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sidebar = self.sidebar.read(cx);
        let (projects, linked) = (
            sidebar.projects().to_vec(),
            sidebar.linked_folders().clone(),
        );
        let dialog = cx.new(|cx| OpenProjectDialog::new(&projects, &linked, request, window, cx));
        let events = cx.subscribe(&dialog, |this, _, event: &OpenProjectEvent, cx| {
            if let OpenProjectEvent::Created(task_id) = event {
                this.open_created(task_id.clone(), cx);
            }
            this.open_project = None;
            cx.notify();
        });
        self.open_project = Some((dialog, events));
        cx.notify();
    }

    fn start_sidebar_resize(&mut self, pointer_x: Pixels, cx: &mut Context<Self>) {
        self.layout.start_resize(f32::from(pointer_x));
        cx.notify();
    }

    fn resize_sidebar(&mut self, pointer_x: Pixels, cx: &mut Context<Self>) {
        if self.layout.resize_to(f32::from(pointer_x)) {
            cx.notify();
        }
    }

    /// Applies the release position too: GPUI swallows the move that starts a
    /// drag, so a quick drag-and-release would otherwise end short.
    fn finish_sidebar_resize(&mut self, pointer_x: Pixels, cx: &mut Context<Self>) {
        self.layout.resize_to(f32::from(pointer_x));
        if self.layout.finish_resize() {
            self.save_layout(cx);
            cx.notify();
        }
    }

    fn save_layout(&mut self, cx: &mut Context<Self>) {
        let (waiting_open, completed_open) = self.sidebar.read(cx).section_state();
        let next = Prefs {
            sidebar_width: self.layout.sidebar_width,
            sidebar_collapsed: self.layout.sidebar_collapsed,
            waiting_open,
            completed_open,
            ..self.prefs.clone()
        };
        if next == self.prefs {
            return;
        }
        self.prefs = next;
        if let Err(error) = self.prefs.save(&self.prefs_path) {
            eprintln!("[dcc-native] could not save the layout: {error}");
        }
    }
}

impl Shell {
    /// The conversation, with the stage over it while it has content: the
    /// conversation stays mounted below the strip, and the Chat tab shrinks
    /// the stage to it.
    fn conversation_with_stage(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let stage = self.stage.read(cx);
        if !stage.has_content() {
            return self.conversation_view();
        }
        let chat = stage.chat_active();
        div()
            .relative()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_1()
                    .flex_col()
                    .min_h_0()
                    .min_w_0()
                    .pt(px(36.0))
                    .child(self.conversation_view()),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .flex()
                    .flex_col()
                    // The conversation stays mounted below: the stage takes
                    // the mouse so a click here never reaches its text.
                    .occlude()
                    .map(|layer| {
                        if chat {
                            layer.h(px(36.0)).overflow_hidden()
                        } else {
                            layer.bottom_0()
                        }
                    })
                    .child(self.stage.clone()),
            )
            .into_any_element()
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx);
        }
        let theme = cx.theme();
        let shell = cx.entity().downgrade();

        div()
            .id("shell")
            .track_focus(&self.focus)
            .relative()
            .flex()
            .size_full()
            .overflow_hidden()
            .bg(theme.colors.background)
            .text_color(theme.colors.foreground)
            .font_family(theme.fonts.sans.clone())
            // The desktop's base text: 16px with Tailwind preflight's 1.5 line height.
            .text_size(px(16.0))
            .line_height(gpui::relative(1.5))
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<SidebarResize>, _, cx| {
                    this.resize_sidebar(event.event.position.x, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &CaptureNote, _, cx| this.capture_note(cx)))
            .on_action(cx.listener(|this, _: &NewConversation, _, cx| this.new_conversation(cx)))
            .on_action(cx.listener(|this, _: &GoTasks, _, cx| this.go(Area::Tasks, cx)))
            .on_action(
                cx.listener(|this, _: &GoPullRequests, _, cx| this.go(Area::PullRequests, cx)),
            )
            .on_action(cx.listener(|this, _: &GoAgents, _, cx| this.go(Area::Agents, cx)))
            .on_action(cx.listener(|this, _: &GoNotes, _, cx| this.go(Area::Notes, cx)))
            .on_action(cx.listener(|this, _: &GoMachines, _, cx| this.go(Area::Machines, cx)))
            .on_action(cx.listener(|this, _: &GoProviders, _, cx| this.go(Area::Providers, cx)))
            .on_action(cx.listener(|this, _: &GoConnectors, _, cx| this.go(Area::Connectors, cx)))
            .on_action(cx.listener(|this, _: &GoSkills, _, cx| this.go(Area::Skills, cx)))
            .on_action(cx.listener(|this, _: &crate::app::agents_menu::OpenAgents, window, cx| {
                this.open_agents(window, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::app::agents_menu::NewAgent, window, cx| {
                this.menu_new_agent(window, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::app::agents_menu::ToggleAgentsPause, _, cx| {
                this.menu_toggle_pause(cx)
            }))
            .on_action(cx.listener(|this, _: &crate::app::agents_menu::StopAllAgents, window, cx| {
                this.menu_stop_all(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleCodeFiles, _, cx| {
                this.toggle_code_column(CodeColumnTab::Files, cx)
            }))
            .on_action(
                cx.listener(|this, _: &ToggleTerminal, window, cx| {
                    this.toggle_terminal(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &ToggleFloatingTerminal, window, cx| {
                this.toggle_floating_terminal(window, cx)
            }))
            // ⌘⇧D: dictate into the conversation's composer, wherever the
            // focus is in the task.
            .on_action(cx.listener(
                |this, _: &crate::screens::composer::ToggleDictation, window, cx| {
                    if this.surface == Surface::Agent {
                        return;
                    }
                    let composer = this.conversation.read(cx).composer.clone();
                    composer.update(cx, |composer, cx| composer.toggle_dictation(window, cx));
                },
            ))
            // ⌘F: find in the conversation.
            .on_action(cx.listener(
                |this, _: &crate::screens::conversation::OpenThreadFind, window, cx| {
                    // On the agents' page it is the room that is searched.
                    if this.surface == Surface::Agent {
                        if let Some((page, _)) = &this.agent_page {
                            page.update(cx, |page, cx| page.open_room_find(window, cx));
                        }
                        return;
                    }
                    this.conversation
                        .update(cx, |conversation, cx| conversation.open_find(window, cx))
                },
            ))
            .on_action(
                cx.listener(|this, _: &palette::OpenCommandPalette, window, cx| {
                    this.open_command_palette(window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &palette::FocusComposer, _, cx| this.focus_composer(cx)),
            )
            // ⌘⇧B: "À parte" beside the task's conversation.
            .on_action(cx.listener(
                |this, _: &crate::screens::conversation::ToggleSideQuestions, window, cx| {
                    if this.conversation.read(cx).workspace_path().is_none() {
                        return;
                    }
                    this.show(Surface::Conversation, cx);
                    this.conversation
                        .update(cx, |conversation, cx| conversation.toggle_side_panel(window, cx))
                },
            ))
            .on_action(
                cx.listener(|this, _: &quick_open::OpenQuickOpen, window, cx| {
                    this.open_quick_open(window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &quick_open::OpenWorkspaceSearch, window, cx| {
                    this.open_workspace_search(window, cx)
                }),
            )
            // ⌘O: the task's folder in the preferred editor.
            .on_action(
                cx.listener(|this, _: &editor::OpenInPreferredEditor, _, cx| {
                    this.open_in_preferred_editor(cx)
                }),
            )
            // Esc outside the terminal hides its dock (the drawer's window listener).
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.terminal.update(cx, |dock, cx| dock.step_back(cx));
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleCodeChanges, _, cx| {
                this.toggle_code_column(CodeColumnTab::Changes, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleCodeHistory, _, cx| {
                this.toggle_code_column(CodeColumnTab::History, cx)
            }))
            .capture_any_mouse_up(cx.listener(|this, event: &MouseUpEvent, _, cx| {
                this.finish_sidebar_resize(event.position.x, cx);
                this.finish_browser_resize(cx);
            }))
            .on_drag_move(cx.listener(
                |this, event: &DragMoveEvent<browser::BrowserResize>, window, cx| {
                    this.resize_browser(f32::from(event.event.position.x), window, cx)
                },
            ))
            .child(SidebarRegion::new(self.sidebar_width()).child(self.sidebar.clone()))
            .children((!self.on_area()).then(|| {
                ResizeHandle::new("sidebar-resize", SidebarResize)
                    .left(px(self.layout.separator_left()))
                    .active(self.layout.is_resizing())
                    .on_start(move |pointer_x, _, cx| {
                        shell
                            .update(cx, |this, cx| this.start_sidebar_resize(pointer_x, cx))
                            .ok();
                    })
            }))
            .children(
                self.code_column_shown(cx)
                    .then(|| self.code_column_view(cx)),
            )
            .child(MainRegion::default().child(match self.surface {
                // No task at all: `WorkspaceBootstrapState`.
                Surface::Conversation if self.sidebar.read(cx).has_open_task() == Some(false) => {
                    bootstrap::render(self, cx)
                }
                Surface::Conversation => {
                    let content = match self.merge_resolver() {
                        Some(resolver) => {
                            self.stage.update(cx, |stage, cx| stage.hide_html(cx));
                            resolver.into_any_element()
                        }
                        None => self.conversation_with_stage(cx),
                    };
                    let content = self.with_browser(content, window, cx);
                    #[cfg(target_os = "macos")]
                    let content = self.with_device(content, cx);
                    self.with_terminal(content, cx)
                }
                Surface::NewTask => {
                    self.hide_browser_page(cx);
                    self.new_task.clone().into_any_element()
                }
                Surface::Agent => {
                    self.hide_browser_page(cx);
                    self.agent_page_element()
                }
                Surface::PullRequests => {
                    self.hide_browser_page(cx);
                    self.pr_hub_element()
                }
                Surface::Notes => {
                    self.hide_browser_page(cx);
                    self.notes_page_element()
                }
                Surface::Skills => {
                    self.hide_browser_page(cx);
                    self.skills_page_element()
                }
                Surface::Place(_) => {
                    self.hide_browser_page(cx);
                    self.place_element()
                }
            }))
            .children(self.floating_terminal_overlay(window, cx))
            .child(self.delivery.overlay.clone())
            .children(self.open_project.as_ref().map(|(dialog, _)| dialog.clone()))
            .children(self.annotation.as_ref().map(|(card, _)| card.clone()))
            .children(
                self.session_search
                    .as_ref()
                    .map(|(search, _)| search.clone()),
            )
            .children(self.settings_overlay())
            .children(self.feedback_overlay())
            .child(self.notes_overlay())
            .children(self.usage_overlay())
            .children(self.palette_overlay())
            .children(self.file_finder_overlay())
            .children(self.help_overlays(cx))
            .child(self.browser_approvals.clone())
            .child(self.computer_approvals.clone())
            .children(self.onboarding_overlay())
            .child(self.cli_updates.clone())
            .children(Toaster::handle(cx))
    }
}
