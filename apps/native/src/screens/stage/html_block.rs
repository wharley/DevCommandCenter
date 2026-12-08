//! "Visualizar" on a reply's ```` ```html ```` block: the "Prévia" tab, the
//! block as a page cut off from the network (`browser::block_page`), or its
//! code, switched like an HTML file's ("Visualização | Código" and reload),
//! with "Isolada · sem rede" beside them. What the page asked of the
//! internet and did not get is said once, on top of it.

use std::sync::Arc;

use gpui::{
    AnyElement, AppContext, Context, Entity, Focusable, SharedString, Window, div, prelude::*, px,
};

use super::Stage;
use super::html_view::HtmlView;
use super::view::tab_base;
use crate::i18n::{Args, Translate};
use crate::screens::browser::block_page;
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, Tooltip};

pub(crate) struct StageHtmlBlock {
    pub(crate) source: String,
    title: Option<String>,
    pub(crate) view: Entity<HtmlView>,
    /// The page shows (else the code).
    pub(crate) showing: bool,
}

impl Stage {
    /// The block's page on the stage, in front, in place of what was there.
    pub fn open_html_block(&mut self, source: String, window: &mut Window, cx: &mut Context<Self>) {
        self.diff = None;
        self.files = None;
        self.session = None;
        self.diagram = None;
        self.commit = None;
        self.chat_active = false;
        let html: Arc<str> = Arc::from(source.as_str());
        self.html_block = Some(StageHtmlBlock {
            title: block_page::title(&source),
            source,
            view: cx.new(|cx| HtmlView::block(html, cx)),
            showing: true,
        });
        window.focus(&self.focus_handle(cx), cx);
        cx.notify();
    }

    fn show_html_block(&mut self, showing: bool, cx: &mut Context<Self>) {
        if let Some(block) = self.html_block.as_mut() {
            block.showing = showing;
            cx.notify();
        }
    }
}

/// The tab: "Prévia · <title>", the X on hover.
pub(super) fn html_block_tab(stage: &Stage, cx: &mut Context<Stage>) -> Option<AnyElement> {
    let block = stage.html_block.as_ref()?;
    let colors = cx.theme().colors.clone();
    let foreground = colors.foreground;
    let title: SharedString = match &block.title {
        Some(title) => format!("{} · {title}", cx.t("htmlBlock.title")).into(),
        None => cx.t("htmlBlock.title"),
    };
    Some(
        tab_base("stage-html-block-tab", !stage.chat_active, cx)
            .group("stage-html-block-tab")
            .px(px(8.0))
            .on_click(cx.listener(|stage, _, window, cx| stage.show_content(window, cx)))
            .child(Icon::new("app-window").size(14.0).stroke(1.8))
            .child(div().max_w(px(260.0)).truncate().child(title))
            .child(
                div()
                    .id("stage-html-block-close")
                    .debug_selector(|| "stage-html-block-close".into())
                    .flex_shrink_0()
                    .rounded(px(4.0))
                    .p(px(2.0))
                    .text_color(colors.muted_foreground)
                    .invisible()
                    .group_hover("stage-html-block-tab", |style| style.visible())
                    .hover(move |style| style.text_color(foreground))
                    .on_click(cx.listener(|stage, _, _, cx| {
                        cx.stop_propagation();
                        stage.close(cx)
                    }))
                    .child(Icon::new("x").size(12.0).stroke(2.0)),
            )
            .into_any_element(),
    )
}

/// Beside the tabs: "Isolada · sem rede", "Visualização | Código", reload.
pub(super) fn html_block_actions(stage: &Stage, cx: &mut Context<Stage>) -> Option<AnyElement> {
    let block = stage.html_block.as_ref()?;
    let colors = cx.theme().colors.clone();
    let showing = block.showing;
    let view = block.view.clone();
    let isolated = div()
        .id("stage-html-block-isolated")
        .debug_selector(|| "stage-html-block-isolated".into())
        .flex()
        .items_center()
        .gap(px(5.0))
        .h(px(22.0))
        .px(px(8.0))
        .rounded_full()
        .border_1()
        .border_color(colors.border)
        .text_size(px(11.0))
        .text_color(colors.muted_foreground)
        .child(Icon::new("lock-keyhole").size(12.0).stroke(1.8))
        .child(cx.t("htmlBlock.isolated"));
    let reload = Button::new("stage-html-block-reload")
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::IconXs)
        .muted()
        .disabled(!showing)
        .on_click(move |_, _, cx| view.update(cx, |view, cx| view.reload(cx)))
        .child(Icon::new("refresh-cw").size(14.0).stroke(1.8));
    Some(
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(4.0))
            .pr(px(8.0))
            .child(Tooltip::text(
                "stage-html-block-isolated-tip",
                isolated,
                cx.t("htmlBlock.isolatedTip"),
            ))
            .child(
                tab_base("stage-html-block-preview", showing, cx)
                    .px(px(8.0))
                    .on_click(cx.listener(|stage, _, _, cx| stage.show_html_block(true, cx)))
                    .child(Icon::new("app-window").size(14.0).stroke(1.8))
                    .child(cx.t("htmlPreview.preview")),
            )
            .child(
                tab_base("stage-html-block-code", !showing, cx)
                    .px(px(8.0))
                    .on_click(cx.listener(|stage, _, _, cx| stage.show_html_block(false, cx)))
                    .child(Icon::new("code-xml").size(14.0).stroke(1.8))
                    .child(cx.t("htmlPreview.code")),
            )
            .child(
                div()
                    .debug_selector(|| "stage-html-block-reload".into())
                    .child(Tooltip::text(
                        "stage-html-block-reload-tip",
                        reload,
                        cx.t("htmlPreview.reload"),
                    )),
            )
            .into_any_element(),
    )
}

pub(super) fn html_block_body(stage: &Stage, cx: &mut Context<Stage>) -> Option<AnyElement> {
    let block = stage.html_block.as_ref()?;
    Some(if block.showing {
        block.view.clone().into_any_element()
    } else {
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(super::source_lines::source_lines(
                "stage-html-block-code-view",
                &block.source,
                None,
                cx,
            ))
            .into_any_element()
    })
}

/// "A página pediu N itens da internet…", over the page until hidden.
pub(super) fn blocked_notice(count: usize, cx: &mut Context<HtmlView>) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let tone = colors.warning;
    div()
        .debug_selector(|| "html-block-blocked".into())
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .px(px(14.0))
        .py(px(7.0))
        .bg(tone.opacity(0.1))
        .border_b_1()
        .border_color(tone.opacity(0.3))
        .text_size(px(12.0))
        .text_color(colors.foreground)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(7.0))
                .min_w_0()
                .child(
                    div()
                        .text_color(tone)
                        .child(Icon::new("shield-alert").size(13.0).stroke(1.8)),
                )
                .child(
                    div()
                        .min_w_0()
                        .child(cx.t_with("htmlBlock.blocked", &Args::count(count as i64))),
                ),
        )
        .child(
            div()
                .id("html-block-blocked-hide")
                .debug_selector(|| "html-block-blocked-hide".into())
                .flex_shrink_0()
                .cursor_pointer()
                .text_color(colors.muted_foreground)
                .hover(|style| style.text_color(colors.foreground))
                .on_click(cx.listener(|view, _, _, cx| view.hide_blocked(cx)))
                .child(cx.t("htmlBlock.hide")),
        )
        .into_any_element()
}
