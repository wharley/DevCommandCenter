//! "Visualizar" on a reply's ```` ```html ```` block: the shell opens it on
//! the stage as a page cut off from the network (`HtmlOpener`). While the
//! reply is still streaming the block is not whole yet, so it says when it
//! opens instead.

use gpui::{AnyElement, App, SharedString, Window, div, prelude::*, px};

use super::MarkdownStyle;
use crate::i18n::Translate;
use crate::theme::ActiveTheme;

/// What "Visualizar" does with the block's source.
pub type OpenHtml = dyn Fn(String, &mut Window, &mut App);

/// The shell puts the page on the stage.
pub struct HtmlOpener(pub std::rc::Rc<OpenHtml>);

impl gpui::Global for HtmlOpener {}

/// An HTML block (`html`, `htm`).
pub fn is_html(language: Option<&str>) -> bool {
    language.is_some_and(|language| {
        language.eq_ignore_ascii_case("html") || language.eq_ignore_ascii_case("htm")
    })
}

/// The header's "Visualizar" (or the note while streaming), when the block
/// is HTML and something can open it.
pub(super) fn action(
    language: Option<&str>,
    code: &str,
    style: MarkdownStyle,
    path: &str,
    cx: &App,
) -> Option<AnyElement> {
    if !is_html(language) || code.trim().is_empty() || !cx.has_global::<HtmlOpener>() {
        return None;
    }
    let colors = &cx.theme().colors;
    if style.streaming {
        return Some(
            div()
                .debug_selector(|| "html-preview-later".into())
                .mr(px(4.0))
                .text_size(px(11.0))
                .text_color(colors.muted_foreground.opacity(0.8))
                .child(cx.t("htmlBlock.later"))
                .into_any_element(),
        );
    }
    let code = code.to_string();
    let hover = colors.accent.opacity(0.7);
    let button = div()
        .id(SharedString::from(format!("{path}-html-preview")))
        .debug_selector(|| "html-preview-open".into())
        .flex()
        .items_center()
        .gap(px(5.0))
        .h(px(24.0))
        .px(px(8.0))
        .mr(px(2.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(colors.border)
        .bg(colors.background)
        .text_size(px(11.5))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(colors.foreground)
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if let Some(opener) = cx.try_global::<HtmlOpener>() {
                let open = opener.0.clone();
                open(code.clone(), window, cx);
            }
        })
        .child(crate::ui::Icon::new("app-window").size(12.0).stroke(1.8))
        .child(cx.t("htmlPreview.visualize"));
    Some(
        crate::ui::Tooltip::text(
            SharedString::from(format!("{path}-html-preview-tip")),
            button,
            cx.t("htmlBlock.open"),
        )
        .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::{
        Modifiers, Render, TestAppContext, VisualTestContext, Window, WindowAppearance, div,
        prelude::*,
    };

    use super::HtmlOpener;
    use crate::markdown::{MarkdownStyle, parse, render_markdown};
    use crate::theme::{Theme, ThemePreference};

    struct Reply {
        markdown: &'static str,
        streaming: bool,
    }

    impl Render for Reply {
        fn render(
            &mut self,
            window: &mut Window,
            cx: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            div().size_full().child(render_markdown(
                &parse(self.markdown),
                MarkdownStyle::reply().streaming(self.streaming),
                "reply",
                window,
                cx,
            ))
        }
    }

    fn reply<'a>(
        markdown: &'static str,
        streaming: bool,
        cx: &'a mut TestAppContext,
    ) -> (&'a mut VisualTestContext, Rc<RefCell<Vec<String>>>) {
        let opened: Rc<RefCell<Vec<String>>> = Rc::default();
        let seen = opened.clone();
        cx.update(|cx| {
            cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
            crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
            cx.set_global(HtmlOpener(Rc::new(move |source, _, _| {
                seen.borrow_mut().push(source)
            })));
        });
        let (_, cx) = cx.add_window_view(move |_, _| Reply {
            markdown,
            streaming,
        });
        cx.run_until_parked();
        (cx, opened)
    }

    #[gpui::test]
    fn visualizar_opens_the_whole_block(cx: &mut TestAppContext) {
        let (cx, opened) = reply(
            "Veja:\n\n```html\n<h1>Oi</h1>\n<p>tchau</p>\n```\n",
            false,
            cx,
        );
        assert!(cx.debug_bounds("html-preview-later").is_none());
        let open = cx.debug_bounds("html-preview-open").expect("Visualizar");
        cx.simulate_click(open.center(), Modifiers::none());
        cx.run_until_parked();
        assert_eq!(opened.borrow().as_slice(), ["<h1>Oi</h1>\n<p>tchau</p>"]);
    }

    #[gpui::test]
    fn while_the_reply_streams_it_says_when_it_opens(cx: &mut TestAppContext) {
        let (cx, _) = reply("```html\n<h1>Oi</h1>\n```\n", true, cx);
        assert!(cx.debug_bounds("html-preview-open").is_none());
        assert!(cx.debug_bounds("html-preview-later").is_some());
    }

    #[gpui::test]
    fn other_blocks_have_no_preview(cx: &mut TestAppContext) {
        let (cx, _) = reply("```css\nh1 { color: red }\n```\n", false, cx);
        assert!(cx.debug_bounds("html-preview-open").is_none());
        assert!(cx.debug_bounds("html-preview-later").is_none());
    }
}
