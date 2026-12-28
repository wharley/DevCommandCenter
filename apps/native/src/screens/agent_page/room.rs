//! The team room (Sala): one conversation with the residents, at the top of
//! the team's column. The person writes once; the rule in
//! `dcc_core::domain::team_room` picks who answers (`@`, the role, who
//! spoke last, the Reviewer) and the message goes to that agent's own
//! conversation, started the first time, where it answers with its memory
//! and tools. The room reads every agent's conversation back (only what is
//! new, when the sidebar sees it change) and shows them together, each
//! answer with its receipt. The whole conversation, with every tool, opens
//! from there.

use std::collections::HashMap;
use std::path::PathBuf;

use dcc_core::domain::agent_conversation::home_project_id;
use dcc_core::domain::team_room::{RouteReason, Teammate, route};
use gpui::{AppContext, Context, Entity, EventEmitter, Subscription, Window};

use crate::data::agent_conversation::ConversationStart;
use crate::data::agents::{AgentRecord, AgentSession, AgentState};
use crate::data::desktop_api::DesktopApi;
use crate::data::team_room::{HomeFeed, RoomLine, Speaker, last_answer, merged};
use crate::i18n::{Args, Translate};
use crate::screens::composer::Composer;
use crate::screens::sidebar::Sidebar;
use crate::ui::{TextArea, TextAreaEvent, Toaster};

pub enum RoomEvent {
    /// An agent's whole conversation, with its tools.
    OpenSession { task_id: String, session_id: String },
    /// A pull request review's code tab.
    OpenPullRequest(String),
    /// A task, on its conversation.
    OpenTask(String),
    /// A task on its "Mudanças" (the change card).
    OpenTaskChanges(String),
    /// The change card's step: the task opens and its own dock shows the
    /// commit's or the pull request's dialog; nothing runs before the
    /// person confirms there.
    DeliverTask {
        task_id: String,
        step: crate::data::task_delivery::DeliveryStep,
    },
    /// The page of an agent on its conversation (a click on its face).
    OpenAgentConversation(String),
    /// An agent's conversation with its panel open ("Ver perfil", "Ajustar"
    /// on its limit card).
    OpenAgent(String),
    /// The name at the top of the conversation: its panel opens or closes.
    ToggleInfo,
    /// "Criar" on an agent proposed: its conversation, the first request
    /// in the field.
    AgentCreated {
        agent_id: String,
        first_request: String,
    },
    /// "Ver máquina": the Máquinas page.
    OpenMachines,
    /// "Editar antes" on an agent proposed.
    EditProposal(dcc_core::domain::agent_proposal::AgentProposal),
    /// "Criar…" on a suggested agent: the editor, filled with it.
    EditDraft(crate::data::agents::AgentRecord),
}

/// A message on its way: shown until the agent's conversation has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub agent_id: String,
    pub text: String,
    pub at: String,
    /// Queued behind the turn at work instead of sent (`room_queue`).
    pub queued: Option<super::room_queue::Queued>,
}

pub struct TeamRoom {
    pub(super) sidebar: Entity<Sidebar>,
    pub(super) composer: Entity<Composer>,
    /// The machine whose team this is (`team_source`); none: this computer.
    pub(super) place: Option<String>,
    /// The DCC the conversations are on: this computer's or the machine's.
    pub(crate) api: Option<DesktopApi>,
    /// The field's hint now (`room_select`).
    pub(super) hint: gpui::SharedString,
    /// "Reconectar" asked and not answered yet (`team_computer_cards`).
    pub(super) reconnecting: bool,
    pub(crate) db_path: PathBuf,
    pub(crate) feeds: Vec<HomeFeed>,
    reading: bool,
    /// When the first read began, while it goes (`room_loading`).
    pub(crate) first_read_since: Option<std::time::Instant>,
    pub(crate) input: Entity<TextArea>,
    pub(crate) pending: Vec<Pending>,
    /// Why a message went to its agent, by agent and text (this run only).
    pub(crate) reasons: HashMap<(String, String), RouteReason>,
    pub(crate) sending: bool,
    /// How long the words were when they first wrapped: the field stays a
    /// box until they are shorter again (`room_composer`).
    pub(crate) field_block: Option<usize>,
    /// The suggestions to pass the turn the person already acted on.
    pub(crate) handoffs: crate::data::room_handoffs::Handoffs,
    /// The conversation's rows, virtualized (`room_list`).
    pub(crate) list: super::room_list::RoomList,
    /// Answers' markdown, parsed once per line (`room_markdown`).
    pub(super) markdown: std::cell::RefCell<super::room_markdown::LineMarkdown>,
    /// The task answers opened in full ("Ler tudo"), by key.
    pub(super) opened_answers: std::cell::RefCell<std::collections::HashSet<String>>,
    /// The change cards' files, read as they show (`room_changes`).
    pub(crate) changes: std::cell::RefCell<super::room_changes::RoomChanges>,
    /// The team above the field while an `@` is typed.
    pub(crate) mention: Option<super::room_mentions::AgentMention>,
    /// The agents with a limit that are past it now (`room_limits`).
    pub(crate) limits: Vec<String>,
    /// "Enquanto você esteve fora": when the person last looked, and what
    /// is unfolded (`room_away`).
    pub(crate) away_seen: crate::data::away::AwaySeen,
    pub(crate) away_open: super::room_away::AwayOpen,
    /// When the completed tasks' space shows, and where that is kept
    /// (none in tests).
    pub(crate) cleanup: crate::data::cleanup_alert::CleanupAlert,
    pub(crate) cleanup_path: Option<PathBuf>,
    /// Selecting and copying the lines' text (`room_copy`).
    pub(crate) copy: super::room_copy::RoomCopy,
    /// "Buscar na sala", while open (`room_find`).
    pub(crate) find: Option<super::room_find::RoomFind>,
    /// The answer the next message replies to (`room_reply`).
    pub(crate) reply: Option<super::room_reply::ReplyTo>,
    /// The one agent shown, on its page's "Conversa" (`room_focus`).
    pub(crate) focus: Option<String>,
    /// The agent's panel is open beside the conversation (the strip's name
    /// stays lit).
    pub(crate) info_open: bool,
    /// Approvals being answered from the room (`room_approvals`).
    pub(crate) answering: std::collections::HashSet<String>,
    /// "Recusar com motivo" open on a request, with its field.
    pub(crate) approval_reason: Option<(String, Entity<crate::ui::TextInput>)>,
    /// Questions being answered in the room's dock (`room_question`).
    pub(crate) questions: super::room_question::RoomQuestions,
    /// Replies agents proposed being edited or sent (`room_replies`).
    pub(crate) replies: super::room_replies::RoomReplies,
    /// Long answers opened past their opening (`room_answer_fold`).
    pub(crate) answers_open: std::collections::HashSet<String>,
    /// Agents proposed that the person answered here, gone at once.
    pub(crate) answered_proposals: Vec<String>,
    /// The team a new project's folders suggest (`room_suggestion`).
    pub(crate) suggestions: super::room_suggestion::TeamSuggestions,
    /// 👍 / 👎 changed here, by answer, before the feed reads them again.
    pub(crate) reacted: HashMap<String, Option<dcc_core::domain::agent_reaction::Reaction>>,
    /// "Guardar como regra?" after a 👎 (`room_reactions`).
    pub(crate) rule: Option<super::room_reactions::RuleDraft>,
    /// A turn at work shown as it goes (`room_live_poll`, `room_live_turn`).
    pub(crate) live: super::room_live_poll::RoomLive,
    /// Each room's unsent words, kept while switching (`room_drafts`).
    pub(crate) drafts: super::room_drafts::RoomDrafts,
    /// The new lines under the person scrolled up (`room_jump`).
    pub(crate) jump: super::room_jump::Jump,
    /// The agent card open on a face or a name (`agent_card`).
    pub(crate) card: super::agent_card::AgentCards,
    /// The Coordinator's "Roda em" in the head (`room_engine`).
    pub(crate) engine: Option<super::room_engine::Engine>,
    /// The pull request cards' clicks and readings (`room_pr_ask`).
    pub(crate) pr_ask: super::room_pr_ask::PrAskRoom,
    /// The picture open in the viewer (`room_reply_images`).
    pub(crate) image_open: Option<crate::data::reply_images::ReplyImage>,
    _subscriptions: [Subscription; 8],
}

impl EventEmitter<RoomEvent> for TeamRoom {}

/// Every conversation an agent has in its home: the team's conversation
/// reads them all.
fn home_sessions(agent: &AgentRecord) -> impl Iterator<Item = &AgentSession> {
    let home = home_project_id(&agent.id);
    agent
        .sessions
        .iter()
        .filter(move |session| session.project_id == home)
}

impl TeamRoom {
    pub fn new(
        place: Option<String>,
        sidebar: Entity<Sidebar>,
        composer: Entity<Composer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx
            .new(|cx| TextArea::new(window, cx).with_placeholder(cx.t("agents.room.placeholder")));
        let subscriptions = [
            // Who works and the inbox's cards follow the sidebar as it reads.
            cx.observe(&sidebar, |room, _, cx| {
                room.sync(cx);
                room.refresh_placeholder(cx);
                cx.notify();
            }),
            // The check-in's cards, as `PrWatch` finds them.
            cx.observe_global::<crate::data::check_ins::CheckIns>(|_, cx| cx.notify()),
            // The routines proposed, as the clock reads them.
            cx.observe_global::<crate::data::routines::Routines>(|_, cx| cx.notify()),
            cx.observe_global::<crate::data::machine_care::MachineCare>(|_, cx| cx.notify()),
            // A frame the shared clock alone asked for keeps the rows.
            // So does one the live poll asked for when only a turn at work
            // moved (`room_live_poll`): the tail is drawn fresh anyway.
            cx.observe_self(|room, cx| {
                let tick = crate::ui::pulse::took_tick(cx.entity_id(), cx);
                let quiet = std::mem::take(&mut room.live.quiet);
                room.list.notified(tick || quiet);
            }),
            // Read by the rows but kept apart from the sidebar: a trigger
            // run (cards, a held trigger) and a pull request review.
            cx.observe_global::<crate::data::agent_triggers::AgentTriggers>(|_, cx| cx.notify()),
            cx.observe_global::<crate::data::pr_review_jobs::PrReviewJobs>(|_, cx| cx.notify()),
            cx.subscribe(&input, |room, _, event, cx| match event {
                TextAreaEvent::Submitted => room.send(cx),
                TextAreaEvent::Changed => {
                    room.tint_mentions(cx);
                    room.update_mention(cx);
                    cx.notify();
                }
                TextAreaEvent::MenuUp => room.move_mention(-1, cx),
                TextAreaEvent::MenuDown => room.move_mention(1, cx),
                TextAreaEvent::MenuAccept => room.accept_mention(None, cx),
                TextAreaEvent::Cancelled => room.close_mention(cx),
                TextAreaEvent::PastedNonText => room.paste_image(cx),
                _ => {}
            }),
        ];
        let here_api = if cfg!(test) { None } else { DesktopApi::load() };
        let api = match &place {
            Some(machine) => here_api.map(|api| api.on_machine(machine)),
            None => here_api,
        };
        let mut room = Self {
            place,
            hint: cx.t("agents.room.placeholder"),
            reconnecting: false,
            sidebar,
            composer,
            api,
            // Tests feed the room themselves, never DCC's own database.
            db_path: if cfg!(test) {
                PathBuf::new()
            } else {
                crate::data::loader::database_path()
            },
            feeds: Vec::new(),
            reading: false,
            first_read_since: None,
            input,
            pending: Vec::new(),
            reasons: HashMap::new(),
            sending: false,
            field_block: None,
            handoffs: crate::data::room_handoffs::Handoffs::load(
                (!cfg!(test)).then(|| crate::prefs::native_file("room-handoffs.json")),
            ),
            list: Default::default(),
            markdown: Default::default(),
            opened_answers: Default::default(),
            changes: Default::default(),
            pr_ask: Default::default(),
            image_open: None,
            mention: None,
            limits: Vec::new(),
            away_seen: crate::data::away::AwaySeen::load(
                (!cfg!(test))
                    .then(|| crate::prefs::native_file("away-seen.json"))
                    .as_deref(),
                chrono::Utc::now(),
            ),
            away_open: Default::default(),
            cleanup: Default::default(),
            cleanup_path: (!cfg!(test)).then(|| crate::prefs::native_file("cleanup-alert.json")),
            copy: super::room_copy::RoomCopy::new(cx),
            find: None,
            reply: None,
            focus: None,
            info_open: false,
            answering: Default::default(),
            approval_reason: None,
            questions: Default::default(),
            replies: Default::default(),
            answers_open: Default::default(),
            answered_proposals: Vec::new(),
            suggestions: super::room_suggestion::TeamSuggestions::load(
                (!cfg!(test)).then(|| crate::prefs::native_file("team-arrival.json")),
            ),
            reacted: HashMap::new(),
            rule: None,
            live: Default::default(),
            drafts: Default::default(),
            jump: Default::default(),
            card: Default::default(),
            engine: None,
            _subscriptions: subscriptions,
        };
        room.reload_cleanup();
        room.read_limits(cx);
        room.sync(cx);
        room.refresh_placeholder(cx);
        room
    }

    /// Reads the conversations that changed since they were read.
    pub(crate) fn sync(&mut self, cx: &mut Context<Self>) {
        // A machine that is away keeps its last reading.
        if self.reading || self.is_away(cx) {
            return;
        }
        let wanted: Vec<(String, String, String)> = self
            .team(cx)
            .iter()
            .flat_map(|agent| {
                home_sessions(agent).map(|session| {
                    (
                        agent.id.clone(),
                        session.session_id.clone(),
                        session.updated_at.clone(),
                    )
                })
            })
            .collect();
        // Conversations gone (an agent deleted) leave the room.
        self.feeds.retain(|feed| {
            wanted
                .iter()
                .any(|(_, session, _)| *session == feed.session_id)
        });
        let stale: Vec<(HomeFeed, String)> = wanted
            .into_iter()
            .filter_map(|(agent, session, updated)| {
                match self.feeds.iter().find(|feed| feed.session_id == session) {
                    Some(feed) if feed.read_at == updated => None,
                    Some(feed) => Some((feed.clone(), updated)),
                    None => Some((HomeFeed::new(&agent, &session), updated)),
                }
            })
            .collect();
        if stale.is_empty() {
            return;
        }
        self.reading = true;
        self.start_first_read();
        let (db, here) = (self.db_path.clone(), self.is_here());
        cx.spawn(async move |this, cx| {
            let asked = stale.len();
            let read: Vec<HomeFeed> = cx
                .background_executor()
                .spawn(async move {
                    // A conversation that cannot be read keeps what it had
                    // until it changes again; a machine's is still to be
                    // read, once it answers.
                    stale
                        .into_iter()
                        .filter_map(|(feed, updated)| {
                            let mut kept = feed.clone();
                            kept.read_at = updated.clone();
                            let read = feed.refresh(&db, &updated).ok();
                            read.or(here.then_some(kept))
                        })
                        .collect()
                })
                .await;
            let _ = this.update(cx, |room, cx| {
                room.reading = false;
                room.first_read_since = None;
                // A turn moved: the cards it may have proposed show now.
                let failed = read.len() < asked;
                if !read.is_empty() {
                    room.refresh_proposed(cx);
                }
                room.take(read);
                room.look_again_for_passes(cx);
                cx.notify();
                // It may have changed again meanwhile; what a machine did
                // not answer waits for the next change of the lists.
                if !failed {
                    room.sync(cx);
                }
            });
        })
        .detach();
    }

    /// The conversations just read, in place of the old ones; a message on
    /// its way leaves once its conversation shows it.
    pub(crate) fn take(&mut self, read: Vec<HomeFeed>) {
        for feed in read {
            match self
                .feeds
                .iter_mut()
                .find(|old| old.session_id == feed.session_id)
            {
                // A live poll may have read further meanwhile: kept.
                Some(old) if feed.last_sequence() < old.last_sequence() => {}
                Some(old) => *old = feed,
                None => self.feeds.push(feed),
            }
        }
        self.forget_settled();
        self.drop_unqueued();
        let here = self.is_here();
        let feeds = &self.feeds;
        self.pending.retain(|pending| {
            !feeds.iter().flat_map(|feed| &feed.lines).any(|line| {
                line.speaker == Speaker::Person
                    && line.agent_id == pending.agent_id
                    && if here {
                        line.text == pending.text && line.at >= pending.at
                    } else {
                        super::room_machine_send::same_message(&pending.text, &line.text)
                            && line.at > pending.at
                    }
            })
        });
    }

    pub(crate) fn lines(&self) -> Vec<&RoomLine> {
        merged(&self.feeds)
    }

    /// Who would answer `text` now, and why.
    pub(crate) fn pick(&self, text: &str, cx: &gpui::App) -> Option<(AgentRecord, RouteReason)> {
        let agents = self.team(cx);
        let team: Vec<Teammate<'_>> = agents
            .iter()
            .map(|agent| Teammate {
                id: &agent.id,
                name: &agent.name,
                preset: agent.preset.as_deref(),
            })
            .collect();
        let lines = self.lines();
        let last = last_answer(&lines, chrono::Utc::now());
        let (mate, reason) = route(
            text,
            &team,
            last.as_ref().map(|(id, minutes)| (id.as_str(), *minutes)),
        )?;
        let agent = agents.iter().find(|agent| agent.id == mate.id)?.clone();
        Some((agent, reason))
    }

    /// The agents at work or waiting on the person in their conversation.
    pub(crate) fn busy(&self, cx: &gpui::App) -> Vec<(AgentRecord, AgentState)> {
        self.team(cx)
            .iter()
            .filter_map(|agent| {
                let state = home_sessions(agent)
                    .map(|session| session.state)
                    .find(|state| matches!(state, AgentState::Working | AgentState::NeedsYou))?;
                Some((agent.clone(), state))
            })
            .collect()
    }

    /// The agent's latest conversation, to open whole.
    pub(crate) fn open_conversation(&mut self, agent_id: &str, cx: &mut Context<Self>) {
        let sidebar = self.sidebar.read(cx);
        let Some(session) = sidebar
            .agent(agent_id)
            .and_then(|agent| super::conversation::room_session(agent))
        else {
            return;
        };
        cx.emit(RoomEvent::OpenSession {
            task_id: session.workspace_id.clone(),
            session_id: session.session_id.clone(),
        });
    }

    pub(crate) fn send(&mut self, cx: &mut Context<Self>) {
        // Its images go as `@/path.png`, as the composer sends them.
        let text = self.prompt_text(cx);
        if text.is_empty() || self.sending {
            return;
        }
        // A reply goes to the agent whose answer it replies to, opening
        // with the quote (`room_reply`).
        let reply = self.current_reply();
        let replied = reply
            .as_ref()
            .and_then(|reply| super::agent_card::agent_of(&self.sidebar, &reply.agent_id, cx));
        let text = match (&reply, &replied) {
            (Some(reply), Some(_)) => super::room_reply::quoted_message(&reply.quote, &text),
            _ => text,
        };
        // On an agent's own "Conversa", it goes straight to that agent.
        let picked = match (self.focused(cx), replied) {
            (Some(agent), _) => Some((agent, None)),
            (None, Some(agent)) => Some((agent, Some(RouteReason::Mention))),
            (None, None) => self
                .pick(&text, cx)
                .map(|(agent, reason)| (agent, Some(reason))),
        };
        let Some((agent, reason)) = picked else {
            Toaster::error(cx.t("agents.room.noAgent"), cx);
            return;
        };
        if self.deliver(agent, text, reason, cx) {
            self.input.update(cx, |area, cx| area.set_text("", cx));
            self.reply = None;
        }
    }

    /// Sends `text` to `agent`'s own conversation (made the first time);
    /// false when it cannot go now (told to the person).
    pub(crate) fn deliver(
        &mut self,
        agent: AgentRecord,
        text: String,
        reason: Option<RouteReason>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.sending {
            return false;
        }
        if !self.is_here() {
            return self.deliver_on_machine(agent, text, reason, cx);
        }
        let (provider, model, options) = match self.agent_turn(&agent, cx) {
            Ok(turn) => turn,
            Err(reason) => {
                Toaster::error(reason, cx);
                return false;
            }
        };
        let Some(api) = self.api.clone() else {
            Toaster::error(cx.t("native.desktopClosed"), cx);
            return false;
        };
        let existing =
            super::conversation::room_session(&agent).map(|session| session.session_id.clone());
        // A turn at work there: it waits for it (`room_queue`).
        let queued = existing
            .clone()
            .filter(|session| self.queues_for(&agent.id, session, cx))
            .map(|session_id| super::room_queue::Queued {
                session_id,
                id: None,
            });
        let queue = queued.is_some();
        // "Parar" closes the conversation: the next message opens it again.
        let stopped = existing.as_deref().is_some_and(|session| {
            self.feeds
                .iter()
                .any(|feed| feed.session_id == session && feed.now.stopped().is_some())
        });
        let home_task = self
            .sidebar
            .read(cx)
            .agent_page(&agent.id)
            .and_then(|data| data.home_task);
        let title = cx
            .t_with(
                "agents.conversation.taskName",
                &Args::default().with("agent", agent.name.clone()),
            )
            .to_string();
        let at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        if let Some(reason) = reason {
            self.reasons
                .insert((agent.id.clone(), text.clone()), reason);
        }
        self.pending.push(Pending {
            agent_id: agent.id.clone(),
            text: text.clone(),
            at,
            queued,
        });
        self.sending = true;
        // What the person just sent shows: back to the bottom.
        self.list.follow();
        // Talking to the agent lifts its brake (`agent_brake`).
        if cx.has_global::<crate::data::agent_triggers::AgentTriggers>() {
            gpui::BorrowAppContext::update_global::<crate::data::agent_triggers::AgentTriggers, _>(
                cx,
                |triggers, _| triggers.attend(&agent.id, chrono::Utc::now()),
            );
        }
        cx.notify();
        let runtime = options.provider_runtime.clone();
        cx.spawn(async move |this, cx| {
            let sent = cx
                .background_executor()
                .spawn({
                    let text = text.clone();
                    async move {
                        let session = match existing {
                            Some(session) => session,
                            None => {
                                api.start_agent_conversation(&ConversationStart {
                                    agent_id: &agent.id,
                                    agent_name: &agent.name,
                                    home_task: home_task.as_deref(),
                                    title: &title,
                                    provider: &provider,
                                    model: model.as_deref(),
                                    runtime: runtime.clone(),
                                })?
                                .1
                            }
                        };
                        if queue {
                            api.queue_turn_for_id(&session, &text, &options).map(Some)
                        } else {
                            if stopped {
                                api.resume(&session)?;
                            }
                            api.send_turn(&session, &text, None, &options).map(|_| None)
                        }
                    }
                })
                .await;
            let _ = this.update(cx, |room, cx| {
                room.sending = false;
                if let Ok(Some(id)) = &sent {
                    room.mark_queued(&text, id.clone());
                }
                if let Err(error) = sent {
                    room.pending.retain(|pending| pending.text != text);
                    let error = error.to_string();
                    if super::room_limits::is_limit_error(&error) {
                        // The card says it and offers "Continuar".
                        room.read_limits(cx);
                    } else {
                        Toaster::error(error, cx);
                    }
                } else if !cfg!(test) {
                    room.sidebar
                        .update(cx, |sidebar, cx| sidebar.reload_now(cx));
                }
                cx.notify();
            });
        })
        .detach();
        true
    }
}
