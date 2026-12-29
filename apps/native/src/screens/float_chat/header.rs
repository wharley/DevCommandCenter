//! The floating conversation's top line: the agent's robot (walking, hand
//! up, at rest), the task's title, how it goes and where; then the DCC and
//! close. The line drags the window.

use gpui::{AnyElement, Context, FontWeight, MouseButton, SharedString, div, prelude::*, px};

use super::{FloatChat, FloatChatEvent};
use crate::agent::{AgentMascot, RobotState};
use crate::data::machine_places;
use crate::i18n::{Args, Translate};
use crate::screens::conversation::float::{self, Phase};
use crate::theme::tailwind as tw;
use crate::theme::{ActiveTheme, Appearance};
use crate::ui::{Icon, Tooltip};

impl FloatChat {
    fn status(phase: Phase, cx: &Context<Self>) -> SharedString {
        let lasting =
            |key: &str, ms: i64| cx.t_with(key, &Args::default().with("time", float::span(ms)));
        match phase {
            Phase::Starting => cx.t("floatChat.starting"),
            Phase::Working(ms) => lasting("floatChat.workingFor", ms),
            Phase::Waiting => cx.t("floatChat.needsYou"),
            Phase::Finished(Some(ms)) => lasting("floatChat.finishedIn", ms),
            Phase::Finished(None) => cx.t("floatChat.finished"),
            Phase::Stopped => cx.t("floatChat.stopped"),
        }
    }

    fn icon_button(
        &self,
        id: &'static str,
        icon: &'static str,
        tip: &str,
        event: FloatChatEvent,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let button = div()
            .id(id)
            .debug_selector(move || id.into())
            .flex()
            .flex_shrink_0()
            .size(px(28.0))
            .items_center()
            .justify_center()
            .rounded(px(9.0))
            .text_color(colors.muted_foreground)
            .cursor_pointer()
            .hover(move |style| style.bg(colors.muted).text_color(colors.foreground))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone())))
            .child(Icon::new(icon).size(16.0));
        Tooltip::text(SharedString::from(format!("{id}-tip")), button, cx.t(tip)).into_any_element()
    }

    pub(super) fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (colors, appearance) = (theme.colors.clone(), theme.appearance);
        let (facts, frame) = {
            let conversation = self.conversation.read(cx);
            (float::facts(conversation), conversation.mascot_frame())
        };
        let robot = match facts.phase {
            Phase::Waiting => RobotState::Waiting,
            Phase::Starting | Phase::Working(_) => RobotState::Working,
            Phase::Finished(_) | Phase::Stopped => RobotState::Idle,
        };
        let title = facts
            .title
            .map(SharedString::from)
            .unwrap_or_else(|| self.seed.title.clone().into());
        let machine = self
            .seed
            .machine
            .as_deref()
            .map(|id| machine_places::of_machine(id).name);
        let place: String = machine
            .into_iter()
            .chain([self.seed.project.clone()])
            .filter(|part| !part.is_empty())
            .map(|part| format!(" · {part}"))
            .collect();
        let status = Self::status(facts.phase, cx);
        let amber = match appearance {
            Appearance::Light => tw::AMBER_700.hsla(),
            Appearance::Dark => tw::AMBER_300.hsla(),
        };
        let provider = facts.provider.as_deref().or(self.seed.provider.as_deref());
        let model = facts.model.as_deref().or(self.seed.model.as_deref());
        div()
            .id("float-header")
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(10.0))
            .pl(px(12.0))
            .pr(px(8.0))
            .py(px(9.0))
            .border_b_1()
            .border_color(colors.border)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
            .child(
                AgentMascot::new(provider, model, robot)
                    .moving(frame)
                    .bare(),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .debug_selector(|| "float-title".into())
                            .truncate()
                            .text_size(px(13.0))
                            .line_height(px(17.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .text_size(px(12.0))
                            .line_height(px(16.0))
                            .text_color(colors.muted_foreground)
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .when(facts.phase == Phase::Waiting, |status| {
                                        status.font_weight(FontWeight::MEDIUM).text_color(amber)
                                    })
                                    .child(status),
                            )
                            // Its own leading space would be trimmed.
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .child(SharedString::from(place.replacen(' ', "\u{a0}", 1))),
                            ),
                    ),
            )
            .child(self.icon_button(
                "float-open-main",
                "arrow-up-right",
                "floatChat.open",
                FloatChatEvent::OpenMain { changes: false },
                cx,
            ))
            .child(self.icon_button(
                "float-close",
                "x",
                "floatChat.close",
                FloatChatEvent::Close,
                cx,
            ))
            .into_any_element()
    }
}
