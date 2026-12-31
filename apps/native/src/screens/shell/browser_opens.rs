//! The agents' Browser opens, once allowed (`handleBrowserOpenApproved`):
//! the shell goes to the task's conversation and, once it shows, opens its
//! Browser on the request's page; when the desktop knows that Browser, its
//! lifecycle token confirms the open (`handleBrowserOpened`). One waiting
//! open per conversation: a newer one replaces it (`enqueueBrowserOpen`).
//! A machine's task opens its page here too, with the person's logins,
//! taking nobody to it once the task was allowed. When the machine opens it
//! in its own browser, the panel only comes to show it, at once or when its
//! conversation shows, and nothing is confirmed.

use std::rc::Rc;

use gpui::{AppContext, Context, Entity, Subscription, Window};

use super::{Shell, Surface};
use crate::data::browser_opens::OpenRequest;
use crate::screens::browser::BrowserRequest;
use crate::screens::browser::approval::{ApprovalEvent, BrowserApprovals, TitleOf};
use crate::screens::conversation::ConversationView;
use crate::screens::sidebar::Sidebar;

/// A request's conversation title: its own when its task is open, else
/// the task's name.
pub(super) fn conversation_titles(
    sidebar: &Entity<Sidebar>,
    conversation: &Entity<ConversationView>,
) -> TitleOf {
    let (titles, names) = (conversation.downgrade(), sidebar.downgrade());
    Rc::new(move |request, cx| {
        let open = titles.upgrade().and_then(|view| {
            let data = view.read(cx).data()?;
            (data.task_id == request.workspace_id).then(|| {
                crate::data::delegation_lineage::session_title(
                    &data.sessions,
                    Some(&request.session_id),
                )
                .map(str::to_string)
            })?
        });
        open.or_else(|| names.upgrade()?.read(cx).task_name(&request.workspace_id))
    })
}

/// The test profile it opens with; none for the person's own logins.
fn profile_of(request: &OpenRequest) -> Option<String> {
    request.is_test().then(|| request.test_profile.clone())
}

/// The card, and the shell following what it allows and what shows.
pub(super) fn new_approvals(
    sidebar: &Entity<Sidebar>,
    conversation: &Entity<ConversationView>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> (Entity<BrowserApprovals>, [Subscription; 2]) {
    let title_of = conversation_titles(sidebar, conversation);
    let api = if cfg!(test) {
        None
    } else {
        crate::data::desktop_api::DesktopApi::load()
    };
    let approvals = cx.new(|cx| BrowserApprovals::new(api, title_of, cx));
    let events = cx.subscribe_in(
        &approvals,
        window,
        |shell, _, event, window, cx| match event {
            ApprovalEvent::Open(request) if shell.opens_behind(request, cx) => {
                shell.open_behind(request.clone(), window, cx);
                if request.here {
                    shell.machine_page_notice(request.clone(), false, window, cx);
                }
            }
            ApprovalEvent::Open(request)
                if request.here && request.preapproved && shell.shows(request, cx) =>
            {
                shell.wait_to_show(request.clone());
                shell.open_waiting_browser(window, cx);
                let in_sight = shell.surface == Surface::Conversation;
                shell.machine_page_notice(request.clone(), in_sight, window, cx);
            }
            ApprovalEvent::Open(request) => shell.open_approved(request.clone(), window, cx),
            ApprovalEvent::Show(request) => shell.show_opened(request.clone(), window, cx),
        },
    );
    let shown = cx.observe_in(conversation, window, |shell, conversation, window, cx| {
        let session = conversation.read(cx).shown_session();
        shell.browser_approvals.update(cx, |approvals, cx| {
            approvals.set_visible_session(session, cx)
        });
        shell.open_waiting_browser(window, cx);
        shell.ask_waiting(window, cx);
    });
    (approvals, [events, shown])
}

impl Shell {
    /// To the task's conversation; its Browser opens once it shows.
    pub(super) fn open_approved(
        &mut self,
        request: OpenRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.wait_to_show(request.clone());
        if self.shows(&request, cx) {
            // On screen already: opening it again would load it all anew.
            self.show(Surface::Conversation, cx);
            self.open_waiting_browser(window, cx);
            return;
        }
        self.go_to_page(request, window, cx);
    }

    /// To the conversation of a page: what waits for it opens there.
    pub(super) fn go_to_page(
        &mut self,
        request: OpenRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sidebar.update(cx, |sidebar, cx| {
            sidebar.reveal_task(&request.workspace_id, cx)
        });
        let (task, session) = (request.workspace_id, request.session_id);
        self.conversation.update(cx, |conversation, cx| {
            conversation.open(&task, Some(session), cx)
        });
        self.show(Surface::Conversation, cx);
        self.open_waiting_browser(window, cx);
    }

    /// Whether its conversation is the one the shell has.
    fn shows(&self, request: &OpenRequest, cx: &Context<Self>) -> bool {
        let view = self.conversation.read(cx);
        view.data().map(|data| data.task_id.as_str()) == Some(request.workspace_id.as_str())
            && view.shown_session().as_deref() == Some(request.session_id.as_str())
    }

    /// A test, or a machine's page, the person already allowed, of a task
    /// that is not on screen.
    fn opens_behind(&self, request: &OpenRequest, cx: &Context<Self>) -> bool {
        let shown = self.conversation.read(cx).data();
        request.preapproved
            && (request.is_test() || request.here)
            && !request.on_machine()
            && shown.map(|data| data.task_id.as_str()) != Some(request.workspace_id.as_str())
    }

    /// The page opens out of sight and nobody is taken anywhere: going to
    /// the task shows it.
    pub(super) fn open_behind(
        &mut self,
        request: OpenRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let asked = BrowserRequest {
            workspace_id: request.workspace_id.clone(),
            session_id: Some(request.session_id.clone()),
            initial_url: Some(request.url.clone()),
            opened_there: false,
            test_profile: profile_of(&request),
        };
        let task = request.workspace_id.clone();
        let mut open = self.new_browser(asked, window, cx);
        open.approval = Some(request);
        let surface = open.surface.clone();
        self.keep_browser_behind(task, open, cx);
        surface.update(cx, |surface, cx| surface.make_hidden_page(window, cx));
    }

    /// A machine's browser opened a page for its task by itself: its panel
    /// shows it, now or once its conversation is on screen. Nobody is taken
    /// there; whoever is not looking hears of it (`browser_notices`).
    pub(super) fn show_opened(
        &mut self,
        request: OpenRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on_screen = self.shows(&request, cx);
        if on_screen {
            self.show_machine_page(&request, window, cx);
        } else {
            self.wait_to_show(request.clone());
        }
        let in_sight = on_screen && self.surface == Surface::Conversation;
        self.machine_page_notice(request, in_sight, window, cx);
    }

    /// Opens once its conversation shows; a newer one replaces it.
    fn wait_to_show(&mut self, request: OpenRequest) {
        let waiting = &mut self.browser.waiting;
        waiting.retain(|open| {
            (open.workspace_id.as_str(), open.session_id.as_str())
                != (request.workspace_id.as_str(), request.session_id.as_str())
        });
        waiting.push(request);
    }

    /// The panel on the page its machine is opening; one already there
    /// follows it by itself.
    fn show_machine_page(
        &mut self,
        request: &OpenRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let there = self.browser.open.as_ref().is_some_and(|open| {
            let surface = open.surface.read(cx);
            let shown = &surface.request;
            surface.watches_machine()
                && shown.workspace_id == request.workspace_id
                && shown.session_id.as_deref() == Some(request.session_id.as_str())
        });
        if !there {
            self.open_browser_on(Some(request.url.clone()), true, None, window, cx);
        }
    }

    /// The conversation on screen has an allowed open waiting: its Browser.
    fn open_waiting_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.browser.waiting.is_empty() {
            return;
        }
        let (task, session) = {
            let view = self.conversation.read(cx);
            (
                view.data().map(|data| data.task_id.clone()),
                view.shown_session(),
            )
        };
        let (Some(task), Some(session)) = (task, session) else {
            return;
        };
        let Some(index) = self
            .browser
            .waiting
            .iter()
            .position(|open| open.workspace_id == task && open.session_id == session)
        else {
            return;
        };
        let request = self.browser.waiting.remove(index);
        if request.on_machine() {
            self.show_machine_page(&request, window, cx);
            return;
        }
        let profile = profile_of(&request);
        self.open_browser_on(Some(request.url.clone()), false, profile, window, cx);
        if let Some(open) = self.browser.open.as_mut() {
            let unwatched = request.is_test() || request.here;
            open.approval = Some(request);
            if unwatched {
                let surface = open.surface.clone();
                surface.update(cx, |surface, cx| surface.make_page_undrawn(window, cx));
            }
        }
    }

    /// The desktop knows the Browser: an open it was for is confirmed.
    pub(super) fn browser_ready(
        &mut self,
        surface: &Entity<crate::screens::browser::BrowserSurface>,
        token: u64,
        cx: &mut Context<Self>,
    ) {
        // Its task may be behind another one already.
        let open = match self.browser.open.as_mut() {
            Some(open) if open.surface == *surface => Some(open),
            _ => self.browser.kept.find(surface),
        };
        let Some(request) = open.and_then(|open| open.approval.take()) else {
            return;
        };
        self.browser_approvals
            .update(cx, |approvals, cx| approvals.confirm(request, token, cx));
    }
}
