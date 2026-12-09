//! The card's first section, "Entrega": where the delivery stands, the
//! branch, the rail (the pull request's step opens it), the next step as a
//! button with the rest under "⋯", and the task's changes. A view of its
//! own, set by the shell from the code column like the header's buttons,
//! so git being read does not draw the conversation again.

use dcc_core::domain::execution_dock::DockStatus;
use gpui::{
    AnyElement, Context, EventEmitter, Hsla, Render, SharedString, Window, div, prelude::*, px,
};

use super::{row, section_label};
use crate::data::delivery_rail::{Standing, Step, StepState};
use crate::i18n::Translate;
use crate::screens::code_column::delivery::{DeliveryDetails, DockControls};
use crate::screens::conversation::header::delivery::{
    DeliveryButtonsEvent, action_label, delivery_menu,
};
use crate::theme::tailwind as tw;
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::delivery_rail::{RailStep, RailTone, delivery_rail};
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, MenuAlign, spinner, tabular_nums};

#[derive(Default)]
pub struct DeliveryCard {
    pub controls: Option<DockControls>,
    pub details: Option<DeliveryDetails>,
}

impl EventEmitter<DeliveryButtonsEvent> for DeliveryCard {}

impl DeliveryCard {
    pub fn set(
        &mut self,
        controls: Option<DockControls>,
        details: Option<DeliveryDetails>,
        cx: &mut Context<Self>,
    ) {
        if self.controls != controls || self.details != details {
            self.controls = controls;
            self.details = details;
            cx.notify();
        }
    }
}

/// The chip's tone: green once it can merge, amber while it waits on
/// someone, quiet otherwise.
fn standing_tone(standing: Standing) -> StateTone {
    match standing {
        Standing::ReadyToMerge | Standing::Merged => StateTone::Done,
        Standing::ChecksFailed => StateTone::Failed,
        Standing::Conflicts | Standing::Blocked | Standing::ChangesRequested => StateTone::NeedsYou,
        _ => StateTone::Quiet,
    }
}

fn chip(text: SharedString, color: Hsla) -> AnyElement {
    div()
        .debug_selector(|| "details-standing".into())
        .min_w_0()
        .truncate()
        .rounded_full()
        .border_1()
        .border_color(color.opacity(0.35))
        .bg(color.opacity(0.08))
        .px(px(7.0))
        .text_size(px(10.0))
        .line_height(px(16.0))
        .text_color(color)
        .child(text)
        .into_any_element()
}

impl Render for DeliveryCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.section(cx) {
            Some(section) => section,
            None => div().into_any_element(),
        }
    }
}

impl DeliveryCard {
    fn section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let details = self.details.clone()?;
        let theme = cx.theme().clone();
        let colors = theme.colors.clone();
        let tone = standing_tone(details.standing);
        let color = match tone {
            StateTone::Quiet => colors.muted_foreground,
            tone => tone.text(&theme),
        };
        let standing = details
            .approvals
            .clone()
            .filter(|_| details.standing == Standing::AwaitingReview)
            .map(|approvals| format!("{} · {approvals}", details.standing_text).into())
            .unwrap_or_else(|| details.standing_text.clone());
        let branch = details.branch.clone().map(|branch| {
            row(
                "details-branch",
                Icon::new("git-branch").size(14.0).into_any_element(),
                div()
                    .font_family(crate::theme::fonts::MONO)
                    .text_size(px(11.5))
                    .child(branch)
                    .into_any_element(),
                None,
                cx,
            )
            .into_any_element()
        });
        // Nothing on the branch yet: the rail would be six empty dots.
        let rail = (details.standing != Standing::Idle).then(|| {
            let url = details.request_url.clone();
            let steps = details
                .steps
                .iter()
                .map(|(step, state, label)| {
                    let tone = match state {
                        StepState::Done => RailTone::Done,
                        StepState::Current => RailTone::Current,
                        StepState::Failed => RailTone::Failed,
                        StepState::Todo => RailTone::Todo,
                    };
                    let rail_step = RailStep::new(step.key(), label.clone(), tone);
                    match (step, url.clone()) {
                        (Step::Request, Some(url)) => {
                            rail_step.on_click(move |_, _, cx| cx.open_url(&url))
                        }
                        _ => rail_step,
                    }
                })
                .collect();
            div()
                .px(px(6.0))
                .pt(px(6.0))
                .pb(px(4.0))
                .child(delivery_rail("details-rail", steps, cx))
        });
        let actions = self
            .controls
            .clone()
            .map(|controls| self.actions(controls, cx));
        let changes = self.controls.as_ref().and_then(|controls| {
            let (additions, deletions) = controls.status.counts();
            let loading = controls.status == DockStatus::Loading;
            if !loading && additions == 0 && deletions == 0 {
                return None;
            }
            let count = if loading {
                spinner("details-changes-loading", 12.0).into_any_element()
            } else {
                div()
                    .flex()
                    .gap(px(4.0))
                    .font_features(tabular_nums())
                    .when(additions > 0, |count| {
                        count.child(
                            div()
                                .text_color(tw::EMERALD_500.hsla())
                                .child(format!("+{additions}")),
                        )
                    })
                    .when(deletions > 0, |count| {
                        count.child(
                            div()
                                .text_color(colors.destructive)
                                .child(format!("−{deletions}")),
                        )
                    })
                    .into_any_element()
            };
            Some(
                row(
                    "details-changes",
                    Icon::new("file-diff").size(14.0).into_any_element(),
                    div().child(cx.t("taskDetails.changes")).into_any_element(),
                    Some(count),
                    cx,
                )
                .on_click(cx.listener(|_, _, _, cx| cx.emit(DeliveryButtonsEvent::ReviewChanges)))
                .into_any_element(),
            )
        });
        Some(
            div()
                .debug_selector(|| "details-delivery".into())
                .flex()
                .flex_col()
                .px(px(6.0))
                .py(px(8.0))
                .border_b_1()
                .border_color(colors.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .pl(px(8.0))
                        .pr(px(4.0))
                        .pb(px(4.0))
                        .child(section_label(cx.t("taskDetails.delivery"), cx))
                        .child(chip(standing, color)),
                )
                .children(branch)
                .children(rail)
                .children(actions)
                .children(changes)
                .into_any_element(),
        )
    }

    /// The next step, one click; every step under "⋯".
    fn actions(&self, controls: DockControls, cx: &mut Context<Self>) -> AnyElement {
        let first = controls.actions.first().copied();
        let label = first
            .as_ref()
            .map(|action| action_label(action, controls.request_label, cx))
            .unwrap_or_else(|| cx.t("composer.executionDock.actions.git"));
        let disabled = controls.loading || first.is_none_or(|action| action.disabled);
        let busy = controls.busy;
        let primary = Button::new("details-next-step")
            .variant(ButtonVariant::Default)
            .size(ButtonSize::Sm)
            .height(28.0)
            .text_size(12.0)
            .disabled(disabled)
            .when(busy, |button| {
                button.child(spinner("details-next-busy", 12.0))
            })
            .child(div().min_w_0().truncate().child(label))
            .when_some(first, |button, action| {
                button.on_click(
                    cx.listener(move |_, _, _, cx| cx.emit(DeliveryButtonsEvent::Run(action))),
                )
            });
        let loading = controls.loading;
        let trigger = move |_open: bool| {
            Button::new("details-more-steps")
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .height(28.0)
                .padding_x(8.0)
                .disabled(loading)
                .child(Icon::new("ellipsis").size(14.0))
                .into_any_element()
        };
        let menu = delivery_menu("details-steps-menu", &controls, trigger, cx)
            .align(MenuAlign::End)
            .min_width(256.0);
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .px(px(8.0))
            .pt(px(4.0))
            .pb(px(4.0))
            .child(div().flex().flex_1().min_w_0().child(primary))
            .child(menu)
            .into_any_element()
    }
}
