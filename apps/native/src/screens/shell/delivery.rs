//! What the conversation header shows of the rest of the window: the code
//! column's delivery (shown whenever it changes, its picks run by the
//! column, its dialogs over the window) and the sidebar's agents.

use gpui::{AppContext, Context, Entity, Subscription, Window};

use super::Shell;
use crate::screens::code_column::delivery::DeliveryOverlay;
use crate::screens::code_column::{CodeColumn, CodeColumnTab};
use crate::screens::conversation::ConversationView;
use crate::screens::conversation::details_card::delivery::DeliveryCard;
use crate::screens::conversation::header::delivery::{DeliveryButtons, DeliveryButtonsEvent};

pub(super) struct DeliveryLink {
    pub overlay: Entity<DeliveryOverlay>,
    buttons: Entity<DeliveryButtons>,
    card: Entity<DeliveryCard>,
    _sync: Subscription,
    _team_sync: Subscription,
    _picks: Subscription,
    _card_picks: Subscription,
    /// A step the room's change card asked for, opened once the column
    /// has read its task (`CodeColumn::follow_requested`).
    _requested: Subscription,
}

pub(super) fn link(
    column: &Entity<CodeColumn>,
    conversation: &Entity<ConversationView>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> DeliveryLink {
    let overlay = cx.new(|cx| DeliveryOverlay::new(column.clone(), cx));
    let buttons = conversation.read(cx).delivery.clone();
    let card = conversation.read(cx).delivery_card.clone();
    let sync = cx.observe(column, |shell, _, cx| shell.sync_delivery(cx));
    // The menu's reviewer follows the task's team (busy, its agents).
    let team = conversation.read(cx).team.clone();
    let team_sync = cx.observe(&team, |shell, _, cx| shell.sync_delivery(cx));
    let picks = cx.subscribe_in(
        &buttons,
        window,
        |shell, _, event: &DeliveryButtonsEvent, window, cx| match event {
            DeliveryButtonsEvent::ReviewChanges => shell.review_changes(cx),
            DeliveryButtonsEvent::Run(action) => shell.run_delivery(*action, window, cx),
            DeliveryButtonsEvent::DeliverProjects => shell
                .code_column
                .update(cx, |column, cx| column.open_batch(window, cx)),
            DeliveryButtonsEvent::AskReviewer(agent) => shell.ask_reviewer(agent, cx),
        },
    );
    // The details card's picks run the same way.
    let card_picks = cx.subscribe_in(
        &card,
        window,
        |shell, _, event: &DeliveryButtonsEvent, window, cx| match event {
            DeliveryButtonsEvent::ReviewChanges => shell.review_changes(cx),
            DeliveryButtonsEvent::Run(action) => shell.run_delivery(*action, window, cx),
            DeliveryButtonsEvent::DeliverProjects => shell
                .code_column
                .update(cx, |column, cx| column.open_batch(window, cx)),
            DeliveryButtonsEvent::AskReviewer(agent) => shell.ask_reviewer(agent, cx),
        },
    );
    let requested = cx.observe_in(column, window, |_, column, window, cx| {
        column.update(cx, |column, cx| column.follow_requested(window, cx))
    });
    DeliveryLink {
        overlay,
        buttons,
        card,
        _sync: sync,
        _team_sync: team_sync,
        _picks: picks,
        _card_picks: card_picks,
        _requested: requested,
    }
}

impl Shell {
    /// The header's buttons follow the column (they redraw only when it
    /// changed what they show).
    fn sync_delivery(&mut self, cx: &mut Context<Self>) {
        let column = self.code_column.read(cx);
        let local = dcc_core::domain::agent_call::has_reviewable_changes(column.status.as_ref());
        // What the branch carries counts too: a task whose pull request is
        // already pushed still has something to review.
        let changes = match (local, column.changes.branch_count()) {
            (Some(true), _) | (_, Some(1..)) => Some(true),
            // So does any other project of the task.
            _ if column.others_have_changes() => Some(true),
            (local, branch) => local.or(branch.map(|_| false)),
        };
        let details = column.delivery_details(cx);
        // The reviewer needs something to review: set before it is read.
        let team = self.conversation.read(cx).team.clone();
        team.update(cx, |team, cx| team.set_has_changes(changes, cx));
        let reviewer = team.read(cx).review_ask();
        let dock = self.code_column.read(cx).dock().map(|mut dock| {
            dock.reviewer = reviewer;
            dock
        });
        self.delivery
            .card
            .update(cx, |card, cx| card.set(dock.clone(), details, cx));
        self.delivery
            .buttons
            .update(cx, |buttons, cx| buttons.set(dock, cx));
        let request = self.code_column.read(cx).test_request();
        self.conversation
            .update(cx, |view, cx| view.set_test_request(request, cx));
        self.sync_terminal_place(cx);
    }

    /// "Pedir revisão ao Revisor" from the delivery menu.
    fn ask_reviewer(&mut self, agent_id: &str, cx: &mut Context<Self>) {
        let agent = agent_id.to_string();
        self.conversation
            .update(cx, |conversation, cx| conversation.call_agent(agent, cx));
    }

    /// The agent each session runs as, for the header's mascots (only when
    /// the sidebar read something new).
    pub(super) fn sync_session_agents(&mut self, cx: &mut Context<Self>) {
        let records: Vec<_> = self.sidebar.read(cx).everyone().cloned().collect();
        let team = self.conversation.read(cx).team.clone();
        team.update(cx, |team, cx| team.set_agents(records.clone(), cx));
        let agents = crate::data::agents::by_session(&records);
        self.conversation.update(cx, |conversation, cx| {
            if *conversation.header.agents != agents {
                conversation.header.agents = std::sync::Arc::new(agents);
                cx.notify();
            }
        });
    }

    /// "Revisar mudanças da tarefa", and the menu's fix or conflicts.
    pub(super) fn review_changes(&mut self, cx: &mut Context<Self>) {
        crate::data::ux_metrics::record("diff_discovered");
        self.set_code_column(true, Some(CodeColumnTab::Changes), cx);
    }

    pub(super) fn run_delivery(
        &mut self,
        action: dcc_core::domain::execution_dock::DockAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.code_column
            .update(cx, |column, cx| column.run_dock_action(action, window, cx));
    }
}
