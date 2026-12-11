//! How the team room draws: the conversation (the person's messages to the
//! right with who took them, each answer with its agent's mascot and
//! receipt), who is at work or waiting, and the field with the team's names
//! to address one and who would answer now.

use gpui::{
    AnyElement, Context, FontWeight, IntoElement, Render, SharedString, Window, div, list,
    prelude::*, px,
};

use super::agent_card::card_trigger;
use super::room::TeamRoom;
use crate::agent::{AgentAvatarView, MoodAvatarView};
use crate::data::agents::AgentRecord;
use crate::data::team_room::RoomLine;
use crate::i18n::{Args, I18n, Locale, Translate};
use crate::markdown::{MarkdownStyle, render_markdown};
use crate::theme::ActiveTheme;

/// The face's side, and so the column the words line up in.
const FACE: f32 = 32.0;

pub(super) fn english(cx: &gpui::App) -> bool {
    cx.try_global::<I18n>()
        .is_some_and(|i18n| i18n.locale() == Locale::En)
}

impl TeamRoom {
    /// "→ Revisor · pelo papel"; nothing for the Coordinator, who takes
    /// whatever names nobody.
    pub(super) fn routed(
        &self,
        agent: &str,
        text: &str,
        name: &str,
        cx: &gpui::App,
    ) -> SharedString {
        if self.is_coordinator(agent, cx) {
            return SharedString::default();
        }
        let to = cx.t_with(
            "agents.room.to",
            &Args::default().with("agent", name.to_string()),
        );
        match self.reasons.get(&(agent.to_string(), text.to_string())) {
            Some(reason) => format!("{to} · {}", cx.t(reason.i18n_key())).into(),
            None => to,
        }
    }

    /// An answer as a flat row: the agent's face, bold name and the time on
    /// one line, the words under; the next answers of a group (`first` is
    /// false) sit under the face with the words alone.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn agent_line(
        &self,
        index: usize,
        (first, steps): (bool, Option<&std::rc::Rc<super::room_steps::StepsRow>>),
        line: &RoomLine,
        agent: &AgentRecord,
        model: &super::room_rows::RoomModel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let blocks = self
            .markdown
            .borrow_mut()
            .get(&line.key, &line.text, &model.mentions);
        let open = self.answers_open.contains(&line.key);
        let shown = super::room_answer_fold::shown(&line.text, &blocks, open);
        let foldable = super::room_answer_fold::shown(&line.text, &blocks, false) < blocks.len();
        let fold = foldable.then(|| self.fold_toggle(&line.key, !open, cx));
        let when = first.then(|| super::room_flow::clock(&line.at, english(cx)));
        // The row is the hover group of its receipt and reactions.
        let group = SharedString::from(format!("room-answer-g-{index}"));
        div()
            .group(group.clone())
            .debug_selector(move || format!("room-answer-{index}"))
            .flex()
            .items_start()
            .gap(px(10.0))
            .child(match first {
                true => div()
                    .debug_selector(move || format!("room-face-{index}"))
                    .flex_none()
                    .child(card_trigger(
                        self,
                        format!("room-face-{index}"),
                        &agent.id,
                        true,
                        AgentAvatarView::new(
                            SharedString::from(format!("room-face-{index}")),
                            &agent.avatar,
                            None,
                            FACE,
                        ),
                        window,
                        cx,
                    ))
                    .into_any_element(),
                // The face's column, empty: the words keep their line.
                false => div().w(px(FACE)).flex_none().into_any_element(),
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .children(when.map(|when| {
                        let name = card_trigger(
                            self,
                            format!("room-name-{index}"),
                            &agent.id,
                            true,
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(colors.foreground)
                                .child(agent.name.clone()),
                            window,
                            cx,
                        );
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(8.0))
                            .child(name)
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(colors.muted_foreground)
                                    .child(when),
                            )
                    }))
                    .children(steps.map(|steps| self.steps_line(index, line, steps, cx)))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(colors.foreground)
                            .child(render_markdown(
                                &blocks[..shown],
                                MarkdownStyle {
                                    size: 13.0,
                                    ..MarkdownStyle::reply()
                                },
                                &format!("room-{}", line.key),
                                window,
                                cx,
                            )),
                    )
                    .children(fold)
                    .child(self.answer_footer(index, line, &group, steps.is_some(), cx))
                    .children(self.report_card(index, line, window, cx))
                    .children(self.rule_field(line, cx)),
            )
            .into_any_element()
    }
}

impl Render for TeamRoom {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        // The rows are read again only when the room's data moved, not on a
        // frame the shared clock alone asked for (`room_list`).
        let scope = self.scope();
        // A conversation at work is read as it goes while this draws.
        self.watch_live(cx);
        let rebuilt = self.list.needs_build(&scope);
        if rebuilt {
            let model = self.build_rows(cx);
            {
                let mut markdown = self.markdown.borrow_mut();
                markdown.roster(&model.mentions);
                markdown.retain(model.answers());
            }
            self.list.take(model);
        }
        self.sync_find(rebuilt, cx);
        let coordinator = self.coordinator(cx);
        let find_bar = self.find_bar(cx);
        let find_button = self.find_button(cx);
        // The questions and approvals wait on the field, not in the list.
        let question = self.question_card(self.questions(&self.list.model().agents), cx);
        let dock = self.approval_dock(self.approvals(&self.list.model().agents), question, cx);
        let whole = self.focus.is_none();
        let unread_bar = self.unread_bar(self.list.model().unread, cx);
        let header = whole.then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .px(px(24.0))
                .pt(px(20.0))
                .pb(px(12.0))
                .border_b_1()
                .border_color(colors.border.opacity(0.7))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .children(coordinator.as_ref().map(|(agent, mood)| {
                                    MoodAvatarView::new("room-coordinator-face", agent, *mood, 24.0)
                                }))
                                .child(
                                    div()
                                        .text_size(px(16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(colors.foreground)
                                        .debug_selector(|| "room-title".into())
                                        .child(match self.room_name(cx) {
                                            Some(project) => cx.t_with(
                                                "agents.room.projectTitle",
                                                &Args::default().with("project", project),
                                            ),
                                            None => self.coordinator_name(cx),
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .children(self.status_chips(cx))
                                .child(find_button)
                                .children(self.pause_button(cx)),
                        ),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(colors.muted_foreground)
                        .child(match self.room_name(cx) {
                            Some(project) => cx.t_with(
                                "agents.room.projectSubtitle",
                                &Args::default().with("project", project),
                            ),
                            None => cx.t("agents.room.subtitle"),
                        }),
                )
                .children(unread_bar)
        });
        // Away from the end: back down, with the lines new since.
        let jump = self.jump_button(cx);
        let trail = self.room_trail(cx);
        let width = self.width.clone();
        let room = cx.entity();
        // The lines' text is selectable, and ⌘C copies it.
        self.copy.selection.begin_frame();
        let selection = self.copy.selection.clone();
        div()
            .debug_selector(|| "team-room".into())
            .track_focus(&self.copy.keys)
            .on_key_down(cx.listener(Self::find_key))
            .on_action(
                cx.listener(|room, _: &crate::app::menus::EditCopy, _, cx| room.copy_selection(cx)),
            )
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .bg(colors.background)
            // On one agent, its page draws the head.
            .children(header)
            .children(find_bar)
            .child(
                div()
                    .id("room-lines")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(Self::select_press))
                    .on_mouse_down(gpui::MouseButton::Right, cx.listener(Self::select_menu))
                    .on_mouse_move(cx.listener(Self::select_drag))
                    .on_mouse_up(gpui::MouseButton::Left, cx.listener(Self::select_release))
                    .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(Self::select_release))
                    .child(
                        list(self.list.state.clone(), move |index, window, cx| {
                            crate::markdown::selection::within(&selection, || {
                                room.update(cx, |room, cx| room.render_item(index, window, cx))
                            })
                        })
                        .size_full(),
                    )
                    .children(self.copy_menu(cx))
                    .children(trail)
                    .child(
                        gpui::canvas(
                            move |bounds, _, _| width.set(f32::from(bounds.size.width)),
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .children(jump),
            )
            .child(self.composer(dock, window, cx))
    }
}
