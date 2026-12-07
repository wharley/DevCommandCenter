//! "Abrir no palco" on a reply's diagram: the "Diagrama" tab, the same
//! source drawn larger as an image (zoom, "Ajustar", copy the picture), or
//! its code, with "Diagrama | Código" and "Copiar código" beside the tabs.
//! A theme change draws it again.

use gpui::{
    AnyElement, AppContext, Context, Entity, Focusable, SharedString, Task, Window, div,
    prelude::*, px,
};

use super::Stage;
use super::image::ImageView;
use crate::i18n::Translate;
use crate::markdown::mermaid::{Failure, Palette, png, view_switch};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon};

/// Pixels per point on the stage: sharp at the zoom's first steps.
const STAGE_SCALE: f32 = 3.0;

pub(crate) struct StageDiagram {
    pub(crate) source: String,
    pub(crate) picture: Picture,
    /// "Código" picked.
    pub(crate) code: bool,
    palette: Palette,
    copied: Option<Task<()>>,
}

pub(crate) enum Picture {
    Drawing(#[allow(dead_code)] Task<()>),
    Ready(Entity<ImageView>),
    Failed(Failure),
}

impl Stage {
    /// The diagram on the stage, in front, in place of what was there.
    pub fn open_diagram(&mut self, source: String, window: &mut Window, cx: &mut Context<Self>) {
        self.diff = None;
        self.files = None;
        self.session = None;
        self.chat_active = false;
        let palette = Palette::of(cx);
        let picture = draw(source.clone(), palette.clone(), cx);
        self.diagram = Some(StageDiagram {
            source,
            picture,
            code: false,
            palette,
            copied: None,
        });
        window.focus(&self.focus_handle(cx), cx);
        cx.notify();
    }

    /// Drawn again in the other theme's colors.
    pub(crate) fn follow_diagram_theme(&mut self, cx: &mut Context<Self>) {
        let palette = Palette::of(cx);
        let Some(diagram) = self.diagram.as_mut() else {
            return;
        };
        if diagram.palette != palette {
            diagram.picture = draw(diagram.source.clone(), palette.clone(), cx);
            diagram.palette = palette;
        }
    }

    fn show_diagram_code(&mut self, code: bool, cx: &mut Context<Self>) {
        if let Some(diagram) = self.diagram.as_mut() {
            diagram.code = code;
            cx.notify();
        }
    }

    fn copy_diagram_code(&mut self, cx: &mut Context<Self>) {
        let Some(diagram) = self.diagram.as_mut() else {
            return;
        };
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(diagram.source.clone()));
        diagram.copied = Some(cx.spawn(async move |stage, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(2000))
                .await;
            let _ = stage.update(cx, |stage, cx| {
                if let Some(diagram) = stage.diagram.as_mut() {
                    diagram.copied = None;
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

/// The PNG drawn off the main thread, then shown as an image.
fn draw(source: String, palette: Palette, cx: &mut Context<Stage>) -> Picture {
    Picture::Drawing(cx.spawn(async move |stage, cx| {
        let drawn = cx
            .background_executor()
            .spawn(async move { png(&source, &palette, STAGE_SCALE) })
            .await;
        let _ = stage.update(cx, |stage, cx| {
            let picture = match drawn {
                Ok(bytes) => {
                    let image =
                        std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes));
                    Picture::Ready(cx.new(|cx| ImageView::from_image(image, cx)))
                }
                Err(failure) => Picture::Failed(failure),
            };
            if let Some(diagram) = stage.diagram.as_mut() {
                diagram.picture = picture;
            }
            cx.notify();
        });
    }))
}

/// The tab: the diagram's icon, "Diagrama", the X on hover.
pub(super) fn diagram_tab(stage: &Stage, cx: &mut Context<Stage>) -> Option<AnyElement> {
    stage.diagram.as_ref()?;
    let colors = cx.theme().colors.clone();
    let foreground = colors.foreground;
    Some(
        super::view::tab_base("stage-diagram-tab", !stage.chat_active, cx)
            .group("stage-diagram-tab")
            .px(px(8.0))
            .on_click(cx.listener(|stage, _, window, cx| stage.show_content(window, cx)))
            .child(Icon::new("workflow").size(14.0).stroke(1.8))
            .child(div().child(cx.t("mermaid.title")))
            .child(
                div()
                    .id("stage-diagram-close")
                    .debug_selector(|| "stage-diagram-close".into())
                    .flex_shrink_0()
                    .rounded(px(4.0))
                    .p(px(2.0))
                    .text_color(colors.muted_foreground)
                    .invisible()
                    .group_hover("stage-diagram-tab", |style| style.visible())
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

/// Beside the tabs: "Diagrama | Código" (when it drew) and "Copiar código".
pub(super) fn diagram_actions(stage: &Stage, cx: &mut Context<Stage>) -> Option<AnyElement> {
    let diagram = stage.diagram.as_ref()?;
    let drew = matches!(diagram.picture, Picture::Ready(_));
    let this = cx.entity().downgrade();
    let switch = drew.then(|| {
        view_switch(
            "stage-diagram-switch".into(),
            diagram.code,
            move |code, cx| {
                let _ = this.update(cx, |stage, cx| stage.show_diagram_code(code, cx));
            },
            cx,
        )
    });
    let copied = diagram.copied.is_some();
    Some(
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(6.0))
            .pr(px(8.0))
            .children(switch)
            .child(
                div().debug_selector(|| "stage-diagram-copy".into()).child(
                    Button::new("stage-diagram-copy")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .muted()
                        .on_click(cx.listener(|stage, _, _, cx| stage.copy_diagram_code(cx)))
                        .child(
                            Icon::new(if copied { "check" } else { "copy" })
                                .size(14.0)
                                .stroke(1.8),
                        )
                        .child(cx.t("mermaid.copy")),
                ),
            )
            .into_any_element(),
    )
}

pub(super) fn diagram_body(stage: &Stage, cx: &mut Context<Stage>) -> Option<AnyElement> {
    let diagram = stage.diagram.as_ref()?;
    let colors = cx.theme().colors.clone();
    let body = match (&diagram.picture, diagram.code) {
        (Picture::Ready(view), false) => view.clone().into_any_element(),
        (Picture::Drawing(_), false) => div()
            .flex()
            .size_full()
            .items_center()
            .justify_center()
            .text_color(colors.muted_foreground)
            .child(crate::ui::spinner("stage-diagram-drawing", 16.0))
            .into_any_element(),
        (picture, _) => {
            let failure = match picture {
                Picture::Failed(failure) => Some(failure),
                _ => None,
            };
            code(&diagram.source, failure, cx)
        }
    };
    Some(
        div()
            .debug_selector(|| "stage-diagram".into())
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(body)
            .into_any_element(),
    )
}

/// The source, numbered; when it did not draw, the reason on top.
fn code(source: &str, failure: Option<&Failure>, cx: &Context<Stage>) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let mono = cx.theme().fonts.mono.clone();
    let reason = failure.map(|failure| {
        let text: SharedString = match failure {
            Failure::TooLarge => cx.t("mermaid.tooLarge"),
            Failure::Syntax { detail, .. } => cx.t_with(
                "mermaid.failed",
                &crate::i18n::Args::default()
                    .with("detail", detail.lines().next().unwrap_or_default()),
            ),
        };
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .px(px(16.0))
            .py(px(8.0))
            .border_b_1()
            .border_color(colors.border)
            .text_size(px(12.0))
            .text_color(colors.destructive)
            .child(Icon::new("circle-alert").size(13.0))
            .child(text)
    });
    let bad = match failure {
        Some(Failure::Syntax { line, .. }) => *line,
        _ => None,
    };
    let rows = source.split('\n').enumerate().map(|(index, line)| {
        let marked = bad == Some(index + 1);
        div()
            .flex()
            .when(marked, |row| row.bg(colors.destructive.opacity(0.1)))
            .child(
                div()
                    .w(px(40.0))
                    .pr(px(12.0))
                    .flex_shrink_0()
                    .text_right()
                    .text_color(colors.muted_foreground.opacity(0.6))
                    .child(SharedString::from((index + 1).to_string())),
            )
            .child(
                div()
                    .whitespace_nowrap()
                    .child(SharedString::from(line.to_string())),
            )
    });
    div()
        .flex()
        .flex_col()
        .size_full()
        .min_h_0()
        .children(reason)
        .child(
            div()
                .id("stage-diagram-code")
                .debug_selector(|| "stage-diagram-code".into())
                .flex_1()
                .min_h_0()
                .overflow_scroll()
                .py(px(12.0))
                .font_family(mono)
                .text_size(px(12.5))
                .line_height(gpui::relative(1.6))
                .text_color(colors.foreground)
                .children(rows),
        )
        .into_any_element()
}
