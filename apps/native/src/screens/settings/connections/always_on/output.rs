//! "Ver saída": what the command printed on the machine, with DCC's own
//! lines ("[DCC 21/12 10:30] …"), read again while it shows.

use crate::i18n::{heard, say};
use std::time::Duration;

use gpui::{
    ClipboardItem, Context, EventEmitter, FontWeight, ScrollHandle, Task, Window, div, prelude::*,
    px,
};

use crate::data::desktop_api::DesktopApi;
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Dialog};

const EVERY: Duration = Duration::from_secs(2);

pub(super) struct Closed;

pub(super) struct Output {
    name: String,
    lines: Option<Vec<String>>,
    error: Option<String>,
    scroll: ScrollHandle,
    _follow: Task<()>,
}

impl EventEmitter<Closed> for Output {}

impl Output {
    pub(super) fn new(api: DesktopApi, id: String, name: String, cx: &mut Context<Self>) -> Self {
        let follow = cx.spawn(async move |this, cx| {
            loop {
                let (asked, id) = (api.clone(), id.clone());
                let read = cx
                    .background_executor()
                    .spawn(async move { asked.always_on_output(&id) })
                    .await;
                let alive = this.update(cx, |this, cx| {
                    match read {
                        Ok(lines) if this.lines.as_ref() != Some(&lines) => {
                            this.lines = Some(lines);
                            this.error = None;
                            this.scroll.scroll_to_bottom();
                        }
                        Ok(_) => return,
                        Err(error) if this.lines.is_none() => {
                            this.error = Some(heard(&error.to_string()));
                        }
                        Err(_) => return,
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    return;
                }
                cx.background_executor().timer(EVERY).await;
            }
        });
        Self {
            name,
            lines: None,
            error: None,
            scroll: ScrollHandle::new(),
            _follow: follow,
        }
    }
}

impl Render for Output {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let colors = theme.colors.clone();
        let mono = theme.fonts.mono.clone();
        let close = cx.entity().downgrade();
        let quiet = match (&self.lines, &self.error) {
            (Some(lines), _) if lines.is_empty() => Some(say("machines.alwaysOn.nothingYet")),
            (Some(_), _) => None,
            (None, Some(error)) => Some(error.clone()),
            (None, None) => Some(say("machines.alwaysOn.readingOutput")),
        };
        let lines = self.lines.clone().unwrap_or_default();
        let empty = lines.is_empty();
        let copied = lines.join("\n");
        Dialog::new("always-on-output", move |_, cx| {
            let _ = close.update(cx, |_, cx| cx.emit(Closed));
        })
        .max_width(720.0)
        .gap(12.0)
        .child(
            div()
                .debug_selector(|| "always-on-output".into())
                .flex()
                .items_center()
                .gap(px(8.0))
                // Level with the dialog's own ✕.
                .mt(px(-7.0))
                .pr(px(32.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.name.clone()),
                )
                .child(
                    Button::new("always-on-output-copy")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .text_size(12.0)
                        .disabled(empty)
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                            crate::ui::Toaster::success(say("machines.alwaysOn.outputCopied"), cx);
                        })
                        .child(say("machines.alwaysOn.copyOutput")),
                ),
        )
        .child(
            div()
                .id("always-on-output-lines")
                .h(px(340.0))
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .rounded(px(10.0))
                .border_1()
                .border_color(colors.border)
                .bg(colors.muted.opacity(0.25))
                .px(px(12.0))
                .py(px(10.0))
                .font_family(mono)
                .text_size(px(11.5))
                .line_height(px(18.0))
                .children(quiet.map(|text| div().text_color(colors.muted_foreground).child(text)))
                .children(lines.into_iter().map(|line| {
                    let ours = line.starts_with("[DCC ");
                    div()
                        .when(ours, |row| row.text_color(colors.muted_foreground))
                        .child(line)
                })),
        )
    }
}
