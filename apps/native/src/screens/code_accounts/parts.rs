//! The pieces the sheets share (`.sheet .hd/.bd/.ft`, `.opt`, `.pvbox`,
//! `.num`, `.wn`, `.input` of the mockup).

use gpui::{
    AnyElement, App, Div, FocusHandle, FontWeight, SharedString, Window, div, prelude::*, px,
};

use crate::data::forge_cli::Forge;
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::{Button, ButtonSize, ButtonVariant, Dialog, Icon};

pub(crate) const WIDTH: f32 = 520.0;

pub(crate) fn forge_icon(forge: Forge) -> &'static str {
    match forge {
        Forge::Github => "github",
        Forge::Gitlab => "gitlab",
    }
}

/// `.pvbox`
pub(crate) fn mark(icon: &'static str, cx: &App) -> Div {
    let colors = &cx.theme().colors;
    div()
        .flex_none()
        .size(px(28.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(colors.border)
        .bg(colors.card)
        .flex()
        .items_center()
        .justify_center()
        .child(Icon::new(icon).size(15.0).color(colors.foreground))
}

/// A name over a quiet line, each cut where it does not fit.
pub(crate) fn two_lines(
    name: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    cx: &App,
) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .truncate()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .child(name.into()),
        )
        .child(
            div()
                .truncate()
                .text_size(px(11.5))
                .text_color(cx.theme().colors.muted_foreground)
                .child(detail.into()),
        )
}

/// `.num`
pub(crate) fn number(value: &'static str, cx: &App) -> Div {
    div()
        .flex_none()
        .size(px(20.0))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(cx.theme().colors.muted)
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .child(value)
}

/// `.row` with its number.
pub(crate) fn step(value: &'static str, text: impl IntoElement, cx: &App) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .text_size(px(12.5))
        .child(number(value, cx))
        .child(div().flex_1().min_w_0().child(text))
}

/// `.wn`: what the person should know before going on.
pub(crate) fn warning(icon: &'static str, text: impl IntoElement, cx: &App) -> Div {
    let tone = StateTone::NeedsYou.text(cx.theme());
    div()
        .flex()
        .items_start()
        .gap(px(9.0))
        .px(px(12.0))
        .py(px(10.0))
        .rounded(px(10.0))
        .bg(tone.opacity(0.12))
        .text_size(px(12.0))
        .line_height(px(18.0))
        .child(
            div()
                .flex_none()
                .mt(px(2.0))
                .child(Icon::new(icon).size(14.0).color(tone)),
        )
        .child(div().flex_1().min_w_0().child(text))
}

/// The bold line of a warning over the rest of it.
pub(crate) fn said(title: String, rest: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
        .child(div().child(rest.into()))
}

/// `.st`: a quiet line with a dot or a spinner before it.
pub(crate) fn status(before: AnyElement, text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(9.0))
        .text_size(px(12.0))
        .text_color(cx.theme().colors.muted_foreground)
        .child(before)
        .child(div().flex_1().min_w_0().child(text.into()))
}

pub(crate) fn dot(tone: StateTone, cx: &App) -> AnyElement {
    div()
        .flex_none()
        .size(px(7.0))
        .rounded_full()
        .bg(tone.text(cx.theme()))
        .into_any_element()
}

/// `.input`
pub(crate) fn field(selector: &'static str, input: impl IntoElement, cx: &App) -> Div {
    let colors = &cx.theme().colors;
    div()
        .debug_selector(move || selector.into())
        .flex()
        .items_center()
        .gap(px(8.0))
        .h(px(32.0))
        .px(px(10.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(colors.foreground)
        .bg(colors.background)
        .text_size(px(12.0))
        .child(input)
}

/// `.opt`: a card that is chosen or not.
pub(crate) fn option(selected: bool, cx: &App) -> Div {
    let colors = &cx.theme().colors;
    div()
        .flex()
        .items_center()
        .gap(px(11.0))
        .min_w_0()
        .px(px(12.0))
        .py(px(10.0))
        .rounded(px(11.0))
        .border_1()
        .border_color(if selected {
            colors.foreground
        } else {
            colors.border
        })
}

pub(crate) fn failure(text: String, cx: &App) -> AnyElement {
    div()
        .debug_selector(|| "code-account-failed".into())
        .text_size(px(12.0))
        .line_height(px(18.0))
        .text_color(cx.theme().colors.destructive)
        .child(text)
        .into_any_element()
}

pub(crate) fn quiet(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    div()
        .text_size(px(12.0))
        .line_height(px(18.0))
        .text_color(cx.theme().colors.muted_foreground)
        .child(text.into())
        .into_any_element()
}

/// A footer button, `strong` for the one that goes on.
pub(crate) fn action(id: &'static str, strong: bool) -> Button {
    Button::new(id)
        .variant(if strong {
            ButtonVariant::Default
        } else {
            ButtonVariant::Outline
        })
        .size(ButtonSize::Sm)
        .text_size(12.5)
}

/// A sheet over the screen.
pub(crate) struct Sheet {
    pub(crate) id: &'static str,
    pub(crate) title: String,
    pub(crate) subtitle: String,
    pub(crate) body: Vec<AnyElement>,
    pub(crate) footer: Vec<AnyElement>,
    /// The field that takes the keyboard when it opens.
    pub(crate) focus: Option<FocusHandle>,
}

impl Sheet {
    pub(crate) fn build(
        self,
        close: impl Fn(&mut Window, &mut App) + Clone + 'static,
        cx: &App,
    ) -> Dialog {
        let colors = cx.theme().colors.clone();
        let id = self.id;
        let on_x = close.clone();
        let header = div()
            .flex()
            .items_start()
            .gap(px(12.0))
            .px(px(22.0))
            .pt(px(18.0))
            .pb(px(12.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(15.0))
                            .line_height(px(20.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.title),
                    )
                    .child(
                        div()
                            .mt(px(3.0))
                            .text_size(px(12.0))
                            .text_color(colors.muted_foreground)
                            .child(self.subtitle),
                    ),
            )
            .child(
                Button::new(SharedString::from(format!("{id}-close")))
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconXs)
                    .on_click(move |_, window, cx| on_x(window, cx))
                    .child(Icon::new("x").size(14.0)),
            );
        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .px(px(22.0))
            .py(px(12.0))
            .border_t_1()
            .border_color(colors.border)
            .bg(colors.muted.opacity(0.25))
            .rounded_b(cx.theme().radius.dialog)
            .children(self.footer);
        let dialog = Dialog::new(id, close)
            .max_width(WIDTH)
            .padding(0.0)
            .gap(0.0)
            .close_button(false)
            .child(
                div()
                    .debug_selector(move || id.into())
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(
                        div()
                            .id(SharedString::from(format!("{id}-body")))
                            .flex()
                            .flex_col()
                            .gap(px(11.0))
                            .max_h(px(460.0))
                            .overflow_y_scroll()
                            .px(px(22.0))
                            .pt(px(2.0))
                            .pb(px(18.0))
                            .children(self.body),
                    )
                    .child(footer),
            );
        match self.focus {
            Some(focus) => dialog.initial_focus(focus),
            None => dialog,
        }
    }
}
