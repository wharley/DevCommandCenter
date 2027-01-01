//! What stops the prompt from going, in one amber line under the
//! destination with what to do about it. The text is never touched.

use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};

use super::QuickComposer;
use crate::data::quick_composer::Launch;
use crate::i18n::{Args, Translate};
use crate::theme::tailwind as tw;
use crate::theme::{ActiveTheme, Appearance};
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon};

/// What an interrupted launch left, said from what its journal knows.
pub(super) fn interrupted(launch: &Launch, cx: &gpui::App) -> SharedString {
    let created = launch.workspace_id.is_some();
    if launch.request.without_project {
        return match launch.error.as_deref().filter(|error| !error.is_empty()) {
            _ if created => cx.t("quickComposer.conversation.createdUnsure"),
            // What went wrong there is the machine's to say.
            Some(error) if launch.request.machine.is_some() => cx.t_with(
                "quickComposer.conversation.notCreatedThere",
                &Args::default().with("error", error.trim_end_matches('.')),
            ),
            Some(_) => cx.t("quickComposer.conversation.notCreated"),
            None => cx.t("quickComposer.conversation.interrupted"),
        };
    }
    match launch.error.as_deref().filter(|error| !error.is_empty()) {
        // It failed before there was a task: its own words say why.
        Some(error) if !created => cx.t_with(
            "quickComposer.notCreated",
            &Args::default().with("error", error),
        ),
        _ if created => cx.t("quickComposer.createdUnsure"),
        _ => cx.t("quickComposer.interrupted"),
    }
}

impl QuickComposer {
    /// Whether a line says why nothing is sent.
    pub(super) fn held(&self, cx: &gpui::App) -> bool {
        self.away() || (self.unfinished() && !self.busy) || (!self.loading && self.blocked(cx))
    }

    fn action(
        &self,
        id: &'static str,
        key: &str,
        act: impl Fn(&mut Self, &mut gpui::Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .debug_selector(move || id.into())
            .flex_shrink_0()
            .child(
                Button::new(id)
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .text_size(12.5)
                    .on_click(cx.listener(move |quick, _, window, cx| act(quick, window, cx)))
                    .child(cx.t(key)),
            )
            .into_any_element()
    }

    /// The one line worth saying now, the most stopping first.
    pub(super) fn notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.busy {
            return None;
        }
        if self.unfinished() {
            let launch = self.launch.as_ref()?;
            let text = interrupted(launch, cx);
            let conversation = launch.request.without_project;
            // It is known that nothing started: only to try again.
            if Self::not_started(launch) {
                let again = self.action(
                    "quick-start-again",
                    "quickComposer.tryAgain",
                    |quick, window, cx| quick.start_again(window, cx),
                    cx,
                );
                return Some(strip("circle-alert", text, vec![again], cx));
            }
            let open = launch.workspace_id.is_some().then(|| {
                self.action(
                    "quick-open-task",
                    if conversation {
                        "quickComposer.conversation.open"
                    } else {
                        "quickComposer.openTask"
                    },
                    |quick, _, cx| quick.open_task(cx),
                    cx,
                )
            });
            let checked = self.action(
                "quick-recover",
                "quickComposer.checked",
                |quick, window, cx| {
                    quick.recover(cx);
                    quick.focus_text(window, cx);
                },
                cx,
            );
            let actions = open.into_iter().chain([checked]).collect();
            return Some(strip("circle-alert", text, actions, cx));
        }
        if let Some(refused) = self.refused.clone() {
            let main = self.open_main(cx);
            return Some(strip("key-round", refused.into(), vec![main], cx));
        }
        if self.away() {
            let args = Args::default().with("name", self.place_name(cx));
            let text = cx.t_with("quickComposer.away", &args);
            let again = self.action(
                "quick-again",
                "quickComposer.tryAgain",
                |quick, window, cx| quick.refresh(window, cx),
                cx,
            );
            let change = self.action(
                "quick-change",
                "quickComposer.change",
                |quick, window, cx| quick.open_chooser(window, cx),
                cx,
            );
            return Some(strip("server-off", text, vec![again, change], cx));
        }
        if let Some(error) = self.error.clone() {
            return Some(strip("circle-alert", error.into(), Vec::new(), cx));
        }
        if self.loading || self.chooser.is_some() {
            return None;
        }
        if self.selection.machine.is_none()
            && self.projects.is_empty()
            && !self.selection.without_project
        {
            let main = self.open_main(cx);
            let text = cx.t("quickComposer.noProjects");
            return Some(strip("folder", text, vec![main], cx));
        }
        if (self.project().is_some() || self.selection.without_project)
            && self.blocked(cx)
            && !self.composer.read(cx).reading_agents()
        {
            let main = self.open_main(cx);
            let text = cx.t("quickComposer.selectModel");
            return Some(strip("circle-alert", text, vec![main], cx));
        }
        None
    }

    fn open_main(&self, cx: &mut Context<Self>) -> AnyElement {
        self.action(
            "quick-open-main",
            "quickComposer.openMain",
            |_, _, cx| {
                cx.emit(super::QuickComposerEvent::OpenTask {
                    workspace_id: None,
                    session_id: None,
                })
            },
            cx,
        )
    }
}

fn strip(
    icon: &'static str,
    text: SharedString,
    actions: Vec<AnyElement>,
    cx: &gpui::App,
) -> AnyElement {
    let theme = cx.theme();
    let (background, tone) = match theme.appearance {
        Appearance::Light => (tw::AMBER_100.hsla(), tw::AMBER_700.hsla()),
        Appearance::Dark => (tw::AMBER_500.alpha(0.16), tw::AMBER_300.hsla()),
    };
    div()
        .debug_selector(|| "quick-notice".into())
        .flex()
        .items_center()
        .gap(px(10.0))
        .mt(px(8.0))
        .mx(px(12.0))
        .pl(px(12.0))
        .pr(px(10.0))
        .py(px(9.0))
        .rounded(px(11.0))
        .bg(background)
        .text_size(px(12.5))
        .line_height(px(18.0))
        .child(Icon::new(icon).size(16.0).stroke(1.8).color(tone))
        .child(div().flex_1().min_w_0().line_clamp(4).child(text))
        .children(actions)
        .into_any_element()
}
