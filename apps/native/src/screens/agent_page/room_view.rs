//! How the team room draws: the conversation (the person's messages to the
//! right with who took them, each answer with its agent's mascot and
//! receipt), who is at work or waiting, and the field with the team's names
//! to address one and who would answer now.

use gpui::{
    AnyElement, Context, FontWeight, IntoElement, Render, SharedString, Window, div, list,
    prelude::*, px, relative,
};

use super::agent_card::card_trigger;
use super::room::TeamRoom;
use crate::agent::{AgentAvatarView, MoodAvatarView};
use crate::data::agents::AgentRecord;
use crate::data::team_room::RoomLine;
use crate::i18n::{Args, I18n, Locale, Translate};
use crate::markdown::{MarkdownStyle, render_markdown};
use crate::theme::ActiveTheme;
use crate::ui::Icon;

/// The face over a group of answers.
const FACE: f32 = 18.0;
/// A bubble's widest, of the column (Synara's 74%).
pub(super) const BUBBLE_WIDTH: f32 = 0.74;
/// How much of itself a conversation not read now shows.
const THREAD_DIMMED: f32 = 0.55;
/// A bubble's corner.
pub(super) const BUBBLE_CORNER: f32 = 18.0;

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

    /// An answer as Synara's mate bubble: on the left in a faint fill, its
    /// agent's face, name and time over the first of a group (`first`); the
    /// next ones join it under a tighter corner. Copy, reply and the
    /// reactions sit at the bubble's side while it is hovered.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn agent_line(
        &self,
        index: usize,
        first: bool,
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
        let images = self.markdown.borrow().images(&line.key);
        let open = self.answers_open.contains(&line.key);
        let shown = super::room_answer_fold::shown(&line.text, &blocks, open);
        let foldable = super::room_answer_fold::shown(&line.text, &blocks, false) < blocks.len();
        let fold = foldable.then(|| self.fold_toggle(&line.key, !open, cx));
        // The row is the hover group of its actions.
        let group = SharedString::from(format!("room-answer-g-{index}"));
        let head = first.then(|| {
            let when = super::room_flow::clock(&line.at, english(cx));
            let face = div()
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
                ));
            let name = card_trigger(
                self,
                format!("room-name-{index}"),
                &agent.id,
                true,
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.foreground)
                    .child(agent.name.clone()),
                window,
                cx,
            );
            div()
                .debug_selector(move || format!("room-head-{index}"))
                .flex()
                .items_center()
                .gap(px(6.0))
                .pl(px(2.0))
                .pb(px(5.0))
                .text_size(px(11.5))
                .text_color(colors.muted_foreground)
                .child(face)
                .child(name)
                .child(format!("· {when}"))
        });
        let bubble = div()
            .debug_selector(move || format!("room-bubble-{index}"))
            .min_w_0()
            .px(px(14.0))
            .py(px(9.0))
            .rounded(px(BUBBLE_CORNER))
            .when(!first, |bubble| bubble.rounded_tl(px(5.0)))
            .bg(colors.foreground.opacity(0.07))
            .text_size(px(13.5))
            .text_color(colors.foreground)
            .child(render_markdown(
                &blocks[..shown],
                MarkdownStyle {
                    size: 13.5,
                    ..MarkdownStyle::reply()
                },
                &format!("room-{}", line.key),
                window,
                cx,
            ))
            .children(fold);
        div()
            .group(group.clone())
            .debug_selector(move || format!("room-answer-{index}"))
            .flex()
            .flex_col()
            .children(head)
            // Synara's message: the bubble fits its text up to BUBBLE_WIDTH,
            // and what can be done with it sits under it, on hover.
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .max_w(relative(BUBBLE_WIDTH))
                    .child(bubble),
            )
            .children(self.reply_thumbs(&format!("room-{}", line.key), &images, cx))
            .child(self.answer_footer(index, line, &group, cx))
            .children(self.report_card(index, line, window, cx))
            .children(self.rule_field(line, cx))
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
        let strip = self.strip_agent(cx).map(|agent| {
            let mood = self
                .sidebar
                .read(cx)
                .mood(&agent.id, cx)
                .unwrap_or_else(|| {
                    crate::agent::Mood::of(crate::data::agents::AgentState::Idle, false, false)
                });
            (agent, mood)
        });
        let find_bar = self.find_bar(cx);
        // The questions and approvals wait on the field, not in the list.
        let question = self.question_card(self.questions(&self.list.model().agents), cx);
        let dock = self.approval_dock(self.approvals(&self.list.model().agents), question, cx);
        let whole = self.focus.is_none();
        let away = if whole { self.away_block(cx) } else { None };
        let engine = self.strip_engine(window, cx);
        let computer = self.computer(cx);
        // A machine away keeps its last reading, dimmed, and a card in
        // place of the field.
        let away_now = self.is_away(cx);
        let foot = match self.computer_card(cx) {
            Some(card) => card,
            None => self.composer(dock, window, cx),
        };
        // Synara's thread strip: the agent's face and name (its panel on a
        // click) and, at the right, the model it runs on.
        let hover = colors.foreground.opacity(0.07);
        let info_open = self.info_open;
        let strip = strip.map(|(agent, mood)| {
            div()
                .h(px(48.0))
                .px(px(16.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .min_w_0()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("room-coordinator-profile")
                                .flex_none()
                                .debug_selector(|| "room-coordinator-profile".into())
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .h(px(32.0))
                                .pl(px(4.0))
                                .pr(px(8.0))
                                .rounded_full()
                                .cursor_pointer()
                                .hover(move |pill| pill.bg(hover))
                                .when(info_open, move |pill| pill.bg(hover))
                                .on_click(cx.listener(|room, _, _, cx| room.toggle_info(cx)))
                                .child(MoodAvatarView::new(
                                    "room-coordinator-face",
                                    &agent.avatar,
                                    mood,
                                    22.0,
                                ))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(colors.foreground)
                                        .debug_selector(|| "room-title".into())
                                        .child(agent.name.clone()),
                                )
                                .child(
                                    Icon::new("chevron-right")
                                        .size(12.0)
                                        .color(colors.muted_foreground),
                                ),
                        )
                        .children(computer),
                )
                .children(engine)
        });
        let header = (strip.is_some() || away.is_some()).then(|| {
            // What happened while away, on the conversation's column.
            let away = away.map(|away| {
                div().px(px(24.0)).py(px(8.0)).child(
                    div()
                        .debug_selector(|| "room-away-column".into())
                        .mx_auto()
                        .w_full()
                        .max_w(px(super::room_composer::MAX_WIDTH))
                        .child(away),
                )
            });
            div().flex().flex_col().children(strip).children(away)
        });
        // Away from the end: back down, with the lines new since.
        let jump = self.jump_button(cx);
        let room = cx.entity();
        // The lines' text is selectable, and ⌘C copies it.
        self.copy.selection.begin_frame();
        let selection = self.copy.selection.clone();
        div()
            .debug_selector(|| "team-room".into())
            .track_focus(&self.copy.keys)
            .capture_key_down(cx.listener(Self::question_key))
            .on_key_down(cx.listener(Self::find_key))
            .on_action(
                cx.listener(|room, _: &crate::app::menus::EditCopy, _, cx| room.copy_selection(cx)),
            )
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .bg(colors.background)
            .children(header)
            .children(find_bar)
            .child(
                div()
                    .id("room-lines")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .when(away_now, |lines| lines.opacity(THREAD_DIMMED))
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
                    .children(jump),
            )
            .child(foot)
            .children(self.image_viewer(window, cx))
    }
}
