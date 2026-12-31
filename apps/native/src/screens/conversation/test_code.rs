//! "O teste precisa de você" when the page waits for a code: the person
//! gives it on the card and DCC types it. It is held only by the field, for
//! as long as the card asks.

use std::cell::RefCell;

use dcc_core::domain::test_run::{TestCode, TestFlowStatus, TestRun};
use gpui::{
    AnyElement, AppContext, Context, Entity, SharedString, Window, div, prelude::*, px,
};

use super::ConversationView;
use super::test_run_card::{quiet, tone};
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, TextInput, TextInputEvent, spinner};

/// What a code has, as the server takes it (`test_runs::plain_code`).
const CODE_CHARS: std::ops::RangeInclusive<usize> = 4..=10;
/// With the spaces and dashes it is pasted with.
const FIELD_CHARS: usize = 24;

/// The field of the test that asks, by its id.
#[derive(Default)]
pub(super) struct CodeField(RefCell<Option<(String, Entity<TextInput>)>>);

fn plain(text: &str) -> String {
    text.chars()
        .filter(|one| !one.is_whitespace() && *one != '-')
        .collect()
}

fn fits(code: &str) -> bool {
    CODE_CHARS.contains(&code.chars().count()) && code.chars().all(|one| one.is_ascii_alphanumeric())
}

impl ConversationView {
    fn code_input(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextInput> {
        if let Some((_, input)) = self.test_code.0.borrow().as_ref().filter(|(of, _)| of == id) {
            return input.clone();
        }
        let input = cx.new(|cx| {
            TextInput::new(window, cx)
                .with_placeholder(cx.t("testRun.code"))
                .with_max_len(FIELD_CHARS)
        });
        let of = id.to_string();
        cx.subscribe(&input, move |view, _, event: &TextInputEvent, cx| match event {
            TextInputEvent::Submitted => view.use_code(of.clone(), cx),
            _ => cx.notify(),
        })
        .detach();
        *self.test_code.0.borrow_mut() = Some((id.to_string(), input.clone()));
        input
    }

    fn typed_code(&self, id: &str, cx: &gpui::App) -> Option<String> {
        let field = self.test_code.0.borrow();
        let (_, input) = field.as_ref().filter(|(of, _)| of == id)?;
        let code = plain(input.read(cx).text());
        fits(&code).then_some(code)
    }

    fn use_code(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(code) = self.typed_code(&id, cx) else {
            return;
        };
        let test = id.clone();
        self.send_to_test(id, cx, move |api| api.give_test_code(&test, &code));
    }

    /// No test asks for a code any more, or the last one went.
    pub(super) fn forget_code(&mut self) {
        self.test_code.0.take();
    }
}

/// The field and "Usar código"; or what DCC is doing with the last one.
pub(super) fn code_row(
    view: &ConversationView,
    run: &TestRun,
    window: &mut Window,
    cx: &mut Context<ConversationView>,
) -> AnyElement {
    let row = div().flex().items_center().gap(px(8.0)).px(px(15.0)).pb(px(11.0));
    if run.code == TestCode::Typing {
        let spin = spinner(SharedString::from(format!("test-code-{}", run.id)), 13.0);
        return row
            .debug_selector(|| "test-code-typing".into())
            .child(div().flex_none().child(spin))
            .child(quiet(cx.t("testRun.typingCode"), cx))
            .into_any_element();
    }
    let input = view.code_input(&run.id, window, cx);
    let ready = view.typed_code(&run.id, cx).is_some();
    let id = run.id.clone();
    let field = div()
        .debug_selector(|| "test-code-field".into())
        .w(px(180.0))
        .min_w_0()
        .h(px(32.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .rounded(px(8.0))
        .border_1()
        .border_color(cx.theme().colors.input)
        .bg(crate::ui::input_fill(cx.theme()))
        .text_size(px(13.0))
        .child(div().flex_1().min_w_0().child(input));
    let row = row.child(field).child(
        Button::new("test-code-use")
            .variant(ButtonVariant::Default)
            .size(ButtonSize::Sm)
            .disabled(!ready || view.test_busy())
            .on_click(cx.listener(move |view, _, _, cx| view.use_code(id.clone(), cx)))
            .child(cx.t("testRun.useCode")),
    );
    let refused = (run.code == TestCode::Refused).then(|| {
        div()
            .debug_selector(|| "test-code-refused".into())
            .px(px(15.0))
            .pb(px(8.0))
            .text_size(px(12.0))
            .text_color(tone(TestFlowStatus::Failed, cx))
            .child(cx.t("testRun.codeRefused"))
    });
    div().children(refused).child(row).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_taken_as_it_is_pasted() {
        assert!(fits(&plain("123 456")));
        assert!(fits(&plain("AB-1234")));
        assert!(!fits(&plain("12")));
        assert!(!fits(&plain("minha senha é outra")));
    }
}
