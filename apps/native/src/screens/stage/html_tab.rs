//! An HTML file's tab: its page ("Visualização", how it opens) or its code
//! in the editor ("Código"), switched in the strip beside a reload. A
//! changed HTML file's diff offers "Visualizar", its page as it is now.

use gpui::{AnyElement, AppContext, Context, Entity, div, prelude::*, px};

use super::Stage;
use super::html_view::HtmlView;
use super::view::tab_base;
use crate::i18n::Translate;
use crate::screens::browser::preview_page::is_html;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, Tooltip};

/// An HTML file's page, beside its editor.
pub(crate) struct HtmlPreview {
    pub view: Entity<HtmlView>,
    /// The page shows (else the code).
    pub showing: bool,
}

impl HtmlPreview {
    pub fn new(root: &str, path: &str, cx: &mut Context<Stage>) -> Option<Self> {
        if !is_html(path) {
            return None;
        }
        let relative = dcc_infra::workspace_file_preview::validate_git_relative_path(path).ok()?;
        let root = std::path::PathBuf::from(root);
        Some(Self {
            view: cx.new(|cx| HtmlView::new(root, relative, cx)),
            showing: true,
        })
    }
}

impl Stage {
    fn active_html(&self) -> Option<&HtmlPreview> {
        self.files.as_ref()?.active()?.html.as_ref()
    }

    /// Each frame: the page shows only while its tab's page is in view.
    pub(super) fn sync_html(&self, cx: &mut Context<Self>) {
        let in_view = !self.chat_active && self.diff.is_none() && self.session.is_none();
        if let Some(block) = &self.html_block {
            let wanted = in_view && block.showing;
            block
                .view
                .update(cx, |view, cx| view.set_wanted(wanted, cx));
        }
        let Some(tabs) = &self.files else {
            return;
        };
        for (at, file) in tabs.files.iter().enumerate() {
            if let Some(html) = &file.html {
                let wanted = in_view && at == tabs.active && html.showing;
                html.view.update(cx, |view, cx| view.set_wanted(wanted, cx));
            }
        }
    }

    /// Another surface took the center: the page must not float over it.
    pub fn hide_html(&self, cx: &mut Context<Self>) {
        if let Some(html) = self.active_html() {
            html.view.update(cx, |view, cx| view.set_wanted(false, cx));
        }
        if let Some(block) = &self.html_block {
            block.view.update(cx, |view, cx| view.set_wanted(false, cx));
        }
    }

    pub(super) fn show_html(&mut self, showing: bool, cx: &mut Context<Self>) {
        if let Some(html) = self
            .files
            .as_mut()
            .and_then(|tabs| tabs.files.get_mut(tabs.active))
            .and_then(|file| file.html.as_mut())
        {
            html.showing = showing;
            cx.notify();
        }
    }
}

/// "Visualização | Código" and the reload, for an HTML file's tab.
pub(super) fn html_switch(stage: &Stage, cx: &mut Context<Stage>) -> Option<AnyElement> {
    let html = stage.active_html()?;
    let showing = html.showing;
    let view = html.view.clone();
    let reload = Button::new("stage-html-reload")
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
            .gap(px(2.0))
            .child(
                tab_base("stage-html-preview", showing, cx)
                    .px(px(8.0))
                    .on_click(cx.listener(|stage, _, _, cx| stage.show_html(true, cx)))
                    .child(Icon::new("app-window").size(14.0).stroke(1.8))
                    .child(cx.t("htmlPreview.preview")),
            )
            .child(
                tab_base("stage-html-code", !showing, cx)
                    .px(px(8.0))
                    .on_click(cx.listener(|stage, _, _, cx| stage.show_html(false, cx)))
                    .child(Icon::new("code-xml").size(14.0).stroke(1.8))
                    .child(cx.t("htmlPreview.code")),
            )
            .child(
                div()
                    .debug_selector(|| "stage-html-reload".into())
                    .child(Tooltip::text(
                        "stage-html-reload-tip",
                        reload,
                        cx.t("htmlPreview.reload"),
                    )),
            )
            .into_any_element(),
    )
}

/// "Visualizar" on a changed HTML file still in the checkout.
pub(super) fn diff_preview(stage: &Stage, cx: &mut Context<Stage>) -> Option<AnyElement> {
    let request = stage.diff.as_ref().map(|diff| diff.request.clone())?;
    if !is_html(&request.path)
        || stage.remote_task.is_some()
        || !std::path::Path::new(&request.root)
            .join(&request.path)
            .is_file()
    {
        return None;
    }
    Some(
        div()
            .flex_shrink_0()
            .pr(px(8.0))
            .debug_selector(|| "stage-diff-preview".into())
            .child(
                Button::new("stage-diff-preview")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .muted()
                    .on_click(cx.listener(move |stage, _, window, cx| {
                        stage.open_file(
                            request.root.clone(),
                            request.path.clone(),
                            None,
                            window,
                            cx,
                        )
                    }))
                    .child(Icon::new("app-window").size(14.0).stroke(1.8))
                    .child(cx.t("htmlPreview.visualize")),
            )
            .into_any_element(),
    )
}
