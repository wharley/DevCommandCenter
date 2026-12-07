//! The reviewer's reading guide in "Código" (the T3 review guide, inside
//! the code that is already there): the files list becomes numbered stops,
//! the stop being read opens its files, the patch says what the stop is for
//! and marks its points on their lines, and "Próxima" (or J and K) walks
//! the order. "Lista" goes back to the forge's order.

use std::collections::HashMap;

use gpui::{
    AnyElement, App, Context, FontWeight, KeyDownEvent, SharedString, Window, div, prelude::*, px,
};

use crate::data::pr_hub::Detail;
use crate::data::pr_review::{Conversations, File};
use crate::data::pr_review_guide::{GuidePoint, ReviewGuide};
use crate::i18n::{Args, Translate};
use crate::screens::pr_hub::PrHub;
use crate::theme::color::mix_srgb;
use crate::theme::tailwind as tw;
use crate::theme::{ActiveTheme, Appearance};
use crate::ui::{Icon, Tooltip, shortcut_keys, surface_edge};

/// The attention's amber, readable on either theme.
fn amber(cx: &App) -> gpui::Hsla {
    if cx.theme().appearance == Appearance::Dark {
        tw::AMBER_300.hsla()
    } else {
        tw::AMBER_700.hsla()
    }
}

fn attention_label(kind: &str) -> String {
    match kind {
        "tradeoff" | "contract" | "product" | "risk" | "accessibility" => {
            format!("pullRequests.guide.attention.{kind}")
        }
        _ => "pullRequests.guide.attention.other".to_string(),
    }
}

impl PrHub {
    /// The guide, when the list follows it ("Roteiro").
    pub(crate) fn guided(&self) -> Option<&ReviewGuide> {
        self.review
            .guide
            .as_ref()
            .filter(|_| !self.review.guide_list)
    }

    /// The code tab's detail as it is now.
    pub(super) fn code_now(&self, cx: &App) -> Option<Detail> {
        let item = self.selected_item(cx)?;
        self.code_read(&item.id)?.as_ref().ok().cloned()
    }

    /// Every file of the stop is marked as seen.
    pub(super) fn stop_read(&self, guide: &ReviewGuide, stop: usize, detail: &Detail) -> bool {
        let files = guide.files_of(stop, detail);
        !files.is_empty() && files.iter().all(|file| self.is_viewed(file))
    }

    /// The stop of the file on screen.
    pub(super) fn current_stop(&self, detail: &Detail) -> Option<usize> {
        let guide = self.guided()?;
        guide.stop_of(&self.current_file(detail)?.path)
    }

    /// Opens the stop's first file (its first point in view).
    pub(crate) fn go_to_stop(&mut self, stop: usize, cx: &mut Context<Self>) {
        let Some(detail) = self.code_now(cx) else {
            return;
        };
        let Some(guide) = self.guided() else {
            return;
        };
        let Some(path) = guide.entry(stop, &detail) else {
            return;
        };
        self.choose_file(path, cx);
    }

    /// The next or the previous stop; from the rest, back to the last stop.
    pub(crate) fn step_stop(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(detail) = self.code_now(cx) else {
            return;
        };
        let Some(count) = self.guided().map(|guide| guide.stops.len()) else {
            return;
        };
        let target = match (self.current_stop(&detail), forward) {
            (Some(stop), true) => stop + 1,
            (Some(stop), false) => match stop.checked_sub(1) {
                Some(stop) => stop,
                None => return,
            },
            (None, true) => return,
            (None, false) => count - 1,
        };
        if target < count {
            self.go_to_stop(target, cx);
        }
    }

    /// J and K, while the code has the keyboard.
    pub(super) fn guide_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        let modified = keystroke.modifiers.control
            || keystroke.modifiers.platform
            || keystroke.modifiers.alt
            || keystroke.modifiers.shift;
        if modified || !self.review.focus.is_focused(window) || self.guided().is_none() {
            return;
        }
        match keystroke.key.as_str() {
            "j" => self.step_stop(true, cx),
            "k" => self.step_stop(false, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// The list's title: the guide's progress, or the files changed.
    pub(super) fn list_title(&self, detail: &Detail, cx: &mut Context<Self>) -> SharedString {
        match self.guided() {
            Some(guide) => {
                let read = (0..guide.stops.len())
                    .filter(|stop| self.stop_read(guide, *stop, detail))
                    .count();
                cx.t_with(
                    "pullRequests.guide.progress",
                    &Args::default()
                        .with("read", read.to_string())
                        .with("total", guide.stops.len().to_string()),
                )
            }
            None => cx.t_with(
                "pullRequests.code.changedFiles",
                &Args::count(detail.files.len() as i64),
            ),
        }
    }

    /// "Roteiro | Lista", when there is a guide.
    pub(super) fn guide_switch(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.review.guide.as_ref()?;
        let colors = cx.theme().colors.clone();
        let list = self.review.guide_list;
        let option = |id: &'static str,
                      label: SharedString,
                      on: bool,
                      to_list: bool,
                      cx: &mut Context<Self>| {
            div()
                .id(id)
                .debug_selector(move || id.to_string())
                .rounded(px(4.0))
                .px(px(6.0))
                .py(px(1.0))
                .text_size(px(10.0))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .map(|option| {
                    if on {
                        option.bg(colors.background).text_color(colors.foreground)
                    } else {
                        option.text_color(colors.muted_foreground)
                    }
                })
                .on_click(cx.listener(move |hub, _, _, cx| {
                    hub.review.guide_list = to_list;
                    cx.notify();
                }))
                .child(label)
        };
        Some(
            div()
                .flex()
                .flex_none()
                .gap(px(1.0))
                .rounded(px(6.0))
                .bg(colors.muted)
                .p(px(2.0))
                .child(option(
                    "pr-guide-show-guide",
                    cx.t("pullRequests.guide.guide"),
                    !list,
                    false,
                    cx,
                ))
                .child(option(
                    "pr-guide-show-list",
                    cx.t("pullRequests.guide.list"),
                    list,
                    true,
                    cx,
                ))
                .into_any_element(),
        )
    }

    /// The numbered dot: the number, filled while read, a check once read.
    fn stop_bullet(number: usize, on: bool, read: bool, cx: &App) -> AnyElement {
        let colors = &cx.theme().colors;
        let dot = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(18.0))
            .rounded_full()
            .text_size(px(10.0))
            .font_weight(FontWeight::SEMIBOLD)
            .font_features(crate::ui::tabular_nums());
        if read && !on {
            return dot
                .border_1()
                .border_color(colors.success.opacity(0.4))
                .text_color(colors.success)
                .child(Icon::new("check").size(11.0).stroke(2.4))
                .into_any_element();
        }
        if on {
            dot.bg(colors.foreground)
                .text_color(colors.background)
                .child(number.to_string())
                .into_any_element()
        } else {
            dot.border_1()
                .border_color(colors.border)
                .text_color(colors.muted_foreground)
                .child(number.to_string())
                .into_any_element()
        }
    }

    /// The list as the guide's stops, the one being read open on its files,
    /// then what no stop owns.
    pub(super) fn guide_rail(
        &self,
        guide: &ReviewGuide,
        detail: &Detail,
        current: Option<&str>,
        talks: &HashMap<String, Conversations>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = cx.theme().clone();
        let colors = &theme.colors;
        let index_of = |file: &File| {
            detail
                .files
                .iter()
                .position(|other| other.path == file.path)
                .unwrap_or(0)
        };
        let open = current.and_then(|path| guide.stop_of(path));
        let mut out = Vec::new();
        if guide.stale(detail) {
            out.push(self.guide_stale(cx));
        }
        for (stop_index, stop) in guide.stops.iter().enumerate() {
            let files = guide.files_of(stop_index, detail);
            if files.is_empty() {
                continue;
            }
            let on = open == Some(stop_index);
            let read = self.stop_read(guide, stop_index, detail);
            let selector = format!("pr-guide-stop-{stop_index}");
            let count = cx.t_with("pullRequests.guide.files", &Args::count(files.len() as i64));
            let look = stop.attention.is_some().then(|| {
                let amber = amber(cx);
                div()
                    .rounded_full()
                    .border_1()
                    .border_color(tw::AMBER_500.hsla().opacity(0.3))
                    .bg(tw::AMBER_500.hsla().opacity(0.1))
                    .px(px(6.0))
                    .text_size(px(9.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(amber)
                    .child(cx.t("pullRequests.guide.lookClosely"))
            });
            out.push(
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .flex()
                    .gap(px(8.0))
                    .items_start()
                    .rounded(px(8.0))
                    .px(px(7.0))
                    .py(px(6.0))
                    .cursor_pointer()
                    .map(|row| {
                        if on {
                            row.bg(mix_srgb(colors.accent_calm, 0.08, colors.background))
                        } else {
                            let hover = colors.accent.opacity(0.5);
                            row.hover(move |row| row.bg(hover))
                        }
                    })
                    .on_click(cx.listener(move |hub, _, window, cx| {
                        hub.review.focus.focus(window, cx);
                        hub.go_to_stop(stop_index, cx);
                    }))
                    .child(Self::stop_bullet(stop_index + 1, on, read, cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .line_height(px(16.0))
                                    .when(on, |title| title.font_weight(FontWeight::MEDIUM))
                                    .text_color(if read && !on {
                                        colors.muted_foreground
                                    } else {
                                        colors.foreground
                                    })
                                    .child(stop.title.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(px(10.0))
                                    .text_color(colors.muted_foreground)
                                    .child(count)
                                    .children(look),
                            ),
                    )
                    .into_any_element(),
            );
            if on {
                for file in files {
                    out.push(self.file_row(index_of(file), file, current, talks, true, cx));
                }
            }
        }
        let rest = guide.rest(detail);
        if !rest.is_empty() {
            let on = current.is_some_and(|path| rest.iter().any(|file| file.path == path));
            out.push(
                div()
                    .debug_selector(|| "pr-guide-rest".into())
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(7.0))
                    .py(px(6.0))
                    .child(Self::stop_bullet(guide.stops.len() + 1, on, false, cx))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .child(cx.t("pullRequests.guide.rest")),
                    )
                    .child(
                        div()
                            .text_size(px(10.0))
                            .text_color(colors.muted_foreground)
                            .child(cx.t_with(
                                "pullRequests.guide.files",
                                &Args::count(rest.len() as i64),
                            )),
                    )
                    .into_any_element(),
            );
            for file in rest {
                out.push(self.file_row(index_of(file), file, current, talks, true, cx));
            }
        }
        out.push(
            div()
                .mt(px(10.0))
                .pt(px(8.0))
                .px(px(8.0))
                .border_t_1()
                .border_color(surface_edge(&theme))
                .text_size(px(10.0))
                .text_color(colors.muted_foreground)
                .child(cx.t("pullRequests.guide.byReviewer"))
                .into_any_element(),
        );
        out
    }

    /// The pull request moved on since the guide was written.
    fn guide_stale(&self, cx: &mut Context<Self>) -> AnyElement {
        let amber = amber(cx);
        div()
            .debug_selector(|| "pr-guide-stale".into())
            .mx(px(4.0))
            .mb(px(8.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(tw::AMBER_500.hsla().opacity(0.3))
            .bg(tw::AMBER_500.hsla().opacity(0.08))
            .p(px(8.0))
            .text_size(px(10.5))
            .line_height(px(15.0))
            .child(
                div()
                    .flex()
                    .gap(px(6.0))
                    .text_color(amber)
                    .child(div().pt(px(2.0)).child(Icon::new("refresh-cw").size(11.0)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(cx.t("pullRequests.guide.stale")),
                    ),
            )
            .into_any_element()
    }

    /// Over the patch: where the stop is in the guide, what it is for, and
    /// the call only the person can make there.
    pub(super) fn stop_header(
        &self,
        detail: &Detail,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let guide = self.guided()?;
        let index = self.current_stop(detail)?;
        let stop = guide.stops.get(index)?;
        let colors = cx.theme().colors.clone();
        let count = guide.stops.len();
        let step = |id: &'static str,
                    icon: &'static str,
                    forward: bool,
                    enabled: bool,
                    cx: &mut Context<Self>| {
            div()
                .id(id)
                .debug_selector(move || id.to_string())
                .flex()
                .items_center()
                .justify_center()
                .size(px(22.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(colors.border)
                .text_color(if enabled {
                    colors.foreground
                } else {
                    colors.muted_foreground.opacity(0.5)
                })
                .when(enabled, |button| {
                    button
                        .cursor_pointer()
                        .on_click(cx.listener(move |hub, _, window, cx| {
                            hub.review.focus.focus(window, cx);
                            hub.step_stop(forward, cx);
                        }))
                })
                .child(Icon::new(icon).size(13.0))
        };
        let attention = stop.attention.as_ref().map(|attention| {
            let amber = amber(cx);
            div()
                .debug_selector(|| "pr-guide-attention".into())
                .flex()
                .gap(px(8.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(tw::AMBER_500.hsla().opacity(0.3))
                .bg(tw::AMBER_500.hsla().opacity(0.08))
                .px(px(10.0))
                .py(px(7.0))
                .text_size(px(11.5))
                .line_height(px(17.0))
                .child(
                    div()
                        .pt(px(2.0))
                        .text_color(amber)
                        .child(Icon::new("eye").size(13.0)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(amber)
                                .child(cx.t(&attention_label(&attention.kind))),
                        )
                        .child(
                            div()
                                .text_color(colors.foreground)
                                .child(attention.note.clone()),
                        ),
                )
        });
        Some(
            div()
                .debug_selector(|| "pr-guide-stop".into())
                .flex()
                .flex_col()
                .flex_none()
                .gap(px(6.0))
                .border_b_1()
                .border_color(colors.border)
                .bg(mix_srgb(colors.sidebar, 0.35, colors.background))
                .px(px(16.0))
                .py(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(colors.muted_foreground)
                                .child(
                                    cx.t_with(
                                        "pullRequests.guide.stopOf",
                                        &Args::default()
                                            .with("stop", (index + 1).to_string())
                                            .with("total", count.to_string()),
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(step(
                                    "pr-guide-previous",
                                    "chevron-up",
                                    false,
                                    index > 0,
                                    cx,
                                ))
                                .child(step(
                                    "pr-guide-next",
                                    "chevron-down",
                                    true,
                                    index + 1 < count,
                                    cx,
                                ))
                                .child(div().ml(px(4.0)).child(shortcut_keys(&["K", "J"], cx))),
                        ),
                )
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(stop.title.clone()),
                )
                .when(!stop.summary.is_empty(), |header| {
                    header.child(
                        div()
                            .text_size(px(12.0))
                            .line_height(px(18.0))
                            .text_color(colors.muted_foreground)
                            .child(stop.summary.clone()),
                    )
                })
                .children(attention)
                .into_any_element(),
        )
    }

    /// Under its line: what the reviewer wants seen there.
    pub(super) fn guide_point(&self, point: &GuidePoint, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let amber = amber(cx);
        let selector = format!("pr-guide-point-{}", point.key());
        div()
            .debug_selector(move || selector)
            .pl(px(98.0))
            .pr(px(16.0))
            .py(px(6.0))
            .child(
                div()
                    .max_w(px(560.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(tw::AMBER_500.hsla().opacity(0.35))
                    .bg(colors.background)
                    .px(px(10.0))
                    .py(px(7.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(amber)
                            .child(Icon::new("eye").size(12.0))
                            .child(cx.t("pullRequests.guide.lookHere")),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .line_height(px(17.0))
                            .text_color(colors.foreground)
                            .child(point.note.clone()),
                    ),
            )
            .into_any_element()
    }

    /// Under the patch: what closes the stop, and the next one.
    pub(super) fn guide_next(&self, detail: &Detail, cx: &mut Context<Self>) -> Option<AnyElement> {
        let guide = self.guided()?;
        let index = self.current_stop(detail)?;
        let colors = cx.theme().colors.clone();
        let files = guide.files_of(index, detail);
        let hint = if self.stop_read(guide, index, detail) {
            cx.t("pullRequests.guide.stopRead")
        } else {
            cx.t_with(
                "pullRequests.guide.markToClose",
                &Args::count(files.len() as i64),
            )
        };
        let next = guide.stops.get(index + 1).map(|stop| {
            let label = cx.t_with(
                "pullRequests.guide.next",
                &Args::default().with("title", stop.title.clone()),
            );
            Tooltip::text(
                "pr-guide-next-stop",
                div()
                    .id("pr-guide-next-stop")
                    .debug_selector(|| "pr-guide-next-stop".into())
                    .flex()
                    .flex_none()
                    .max_w(px(320.0))
                    .items_center()
                    .gap(px(6.0))
                    .rounded(px(7.0))
                    .border_1()
                    .border_color(colors.border)
                    .px(px(10.0))
                    .py(px(4.0))
                    .text_size(px(11.0))
                    .cursor_pointer()
                    .hover(|button| button.bg(colors.accent.opacity(0.5)))
                    .on_click(cx.listener(move |hub, _, window, cx| {
                        hub.review.focus.focus(window, cx);
                        hub.go_to_stop(index + 1, cx);
                    }))
                    .child(div().min_w_0().truncate().child(label))
                    .child(Icon::new("arrow-right").size(12.0)),
                cx.t("pullRequests.guide.nextTip"),
            )
        });
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .border_t_1()
                .border_color(colors.border)
                .px(px(14.0))
                .py(px(8.0))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(11.0))
                        .text_color(colors.muted_foreground)
                        .child(hint),
                )
                .children(next)
                .into_any_element(),
        )
    }
}
