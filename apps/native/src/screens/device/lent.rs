//! The panel of a machine's task: the simulator is this Mac's, the app and
//! its server are the machine's. A strip under the bar names the machine
//! and says whether the port answers; over the dimmed screen, a note asks
//! for what is missing: the server running there, or the project's Expo Go
//! here (`docs/mockups/simulador-na-maquina.html`, local).

use std::time::Duration;

use dcc_server::device_lend::{self, project};
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};
use project::{ExpoGo, Shown};

use super::floating::Presentation;
use super::{DeviceEvent, DevicePanel, Phase};
use crate::data::task_place::TaskPlace;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon};

/// How often the panel reads what the server knows of the project.
const EVERY: Duration = Duration::from_secs(1);

/// The machine whose task is on screen, and its project on the simulator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Lent {
    pub(crate) machine: String,
    pub(crate) connected: bool,
    pub(crate) project: Option<Shown>,
}

impl DevicePanel {
    /// Keeps `lent` current for the panel's life.
    pub(super) fn follow_lent(cx: &mut Context<Self>) -> gpui::Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(EVERY).await;
                if this.update(cx, |panel, cx| panel.read_lent(cx)).is_err() {
                    return;
                }
            }
        })
    }

    fn read_lent(&mut self, cx: &mut Context<Self>) {
        // A simulator no task holds any more leaves its project.
        project::keep(|udid| {
            self.owners.owner(udid).is_some()
                || self.current.as_ref().is_some_and(|sim| sim.udid == udid)
        });
        let lent = self
            .task
            .as_ref()
            .and_then(|task| TaskPlace::machine_of_task(&task.task_id))
            .and_then(|id| device_lend::machine(&id))
            .map(|(machine, connected)| Lent {
                machine,
                connected,
                project: self
                    .current
                    .as_ref()
                    .and_then(|sim| project::shown(&sim.udid)),
            });
        self.set_lent(lent, cx);
    }

    pub(crate) fn set_lent(&mut self, lent: Option<Lent>, cx: &mut Context<Self>) {
        if self.lent == lent {
            return;
        }
        let asks = |lent: &Option<Lent>| {
            lent.as_ref()
                .and_then(|lent| lent.project.as_ref())
                .is_some_and(|project| project.expo_go == Some(ExpoGo::Missing))
        };
        // The agent waits for this answer: the corner's picture has no room
        // for the question, so the panel comes beside the conversation.
        let dock = asks(&lent) && !asks(&self.lent);
        self.lent = lent;
        if dock {
            self.set_presentation(Presentation::Docked, cx);
        }
        cx.notify();
    }

    /// The strip under the bar.
    pub(super) fn lent_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let lent = self.lent.as_ref()?;
        let colors = cx.theme().colors.clone();
        let port = |project: &Shown| Args::default().with("port", project.port.to_string());
        let alert = |text: SharedString| {
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(5.0))
                .text_color(colors.warning_foreground)
                .child(Icon::new("triangle-alert").size(12.0))
                .child(text)
        };
        let state = match &lent.project {
            _ if !lent.connected => Some(alert(cx.t("device.lent.offline"))),
            Some(project) if !project.answering => {
                Some(alert(cx.t_with("device.lent.silent", &port(project))))
            }
            Some(project) => Some(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(5.0))
                    .child(div().size(px(6.0)).rounded_full().bg(colors.success))
                    .child(cx.t_with("device.lent.port", &port(project))),
            ),
            None => None,
        };
        Some(
            div()
                .debug_selector(|| "device-lent".into())
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .h(px(28.0))
                .px(px(12.0))
                .border_b_1()
                .border_color(colors.border.opacity(0.6))
                .text_size(px(12.0))
                .text_color(colors.muted_foreground)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .min_w_0()
                        .text_color(colors.foreground)
                        .child(Icon::new("server").size(12.0))
                        .child(div().min_w_0().truncate().child(lent.machine.clone())),
                )
                .children(state)
                .into_any_element(),
        )
    }

    /// The note over the dimmed screen: what is missing and what to press.
    pub(super) fn lent_note(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let lent = self.lent.as_ref()?;
        if self.phase != Phase::Live {
            return None;
        }
        let project = lent.project.as_ref().filter(|_| lent.connected)?;
        let udid = self.current.as_ref()?.udid.clone();
        let button = |id: &'static str, variant: ButtonVariant, key: &str, cx: &Context<Self>| {
            Button::new(id)
                .variant(variant)
                .size(ButtonSize::Sm)
                .child(cx.t(key))
        };
        let answer = |id: &'static str, key: &str, install: bool, cx: &mut Context<Self>| {
            let udid = udid.clone();
            let variant = if install {
                ButtonVariant::Default
            } else {
                ButtonVariant::Outline
            };
            button(id, variant, key, cx)
                .on_click(cx.listener(move |panel, _, _, cx| {
                    project::answer_expo_go(&udid, install);
                    panel.read_lent(cx);
                }))
                .into_any_element()
        };
        let (title, body, actions) = match (&project.expo_go, project.answering) {
            (Some(ExpoGo::Installing), _) => (
                cx.t("device.lent.expoGo.installing"),
                cx.t("device.lent.expoGo.wait"),
                vec![crate::ui::spinner("device-expo-go", 16.0).into_any_element()],
            ),
            (Some(state), _) => {
                let (body, install) = match state {
                    ExpoGo::Failed(why) => (why.clone().into(), "device.retry"),
                    _ => (
                        cx.t("device.lent.expoGo.body"),
                        "device.lent.expoGo.install",
                    ),
                };
                (
                    cx.t("device.lent.expoGo.title"),
                    body,
                    vec![
                        answer("device-expo-later", "device.lent.expoGo.later", false, cx),
                        answer("device-expo-install", install, true, cx),
                    ],
                )
            }
            (None, false) => {
                let args = Args::default().with("port", project.port.to_string());
                let kind = if project.expo { "expo" } else { "page" };
                let request = cx.t_with(&format!("device.lent.{kind}.request"), &args);
                (
                    cx.t(&format!("device.lent.{kind}.title")),
                    cx.t_with("device.lent.silentBody", &args),
                    vec![
                        button(
                            "device-ask-agent",
                            ButtonVariant::Outline,
                            "device.lent.askAgent",
                            cx,
                        )
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(DeviceEvent::AskAgent(request.to_string()));
                        }))
                        .into_any_element(),
                    ],
                )
            }
            (None, true) => return None,
        };
        let colors = cx.theme().colors.clone();
        let theme_shadow = gpui::BoxShadow {
            color: gpui::black().opacity(0.3),
            offset: gpui::point(px(0.0), px(16.0)),
            blur_radius: px(40.0),
            spread_radius: px(-12.0),
            inset: false,
        };
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .px(px(10.0))
                .bg(colors.background.opacity(0.65))
                .child(
                    div()
                        .id("device-lent-note")
                        .debug_selector(|| "device-lent-note".into())
                        // Its buttons are the panel's, not touches.
                        .occlude()
                        .w_full()
                        .rounded(px(12.0))
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.card)
                        .shadow(vec![theme_shadow])
                        .p(px(13.0))
                        .text_size(px(13.0))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(
                            div()
                                .mt(px(4.0))
                                .mb(px(11.0))
                                .text_size(px(12.0))
                                .text_color(colors.muted_foreground)
                                .child(body),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .justify_end()
                                .gap(px(7.0))
                                .children(actions),
                        ),
                )
                .into_any_element(),
        )
    }
}
