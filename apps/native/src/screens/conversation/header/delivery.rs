//! `WorkspaceDeliveryControls`, after the Browser: "Revisar mudanças da
//! tarefa" with the local +/− (the branch's when the tree is clean), and
//! the delivery menu named after its next step ("Ações git" with every
//! step, the next one in bold). A view of its own: the shell sets it from
//! the code column and hears its picks, without the conversation drawn
//! again each time git is read.

use dcc_core::domain::commit_mode::{CommitButtonStatus, commit_translation_key};
use dcc_core::domain::execution_dock::{DockAction, DockActionId, DockRunMode, DockStatus};
use gpui::{
    AnyElement, App, Context, EventEmitter, Render, SharedString, Window, div, prelude::*, px,
};

use crate::i18n::{Args, Translate};
use crate::project::{GlyphSize, ProjectGlyph};
use crate::screens::code_column::delivery::{DockControls, DockProject};
use crate::theme::ActiveTheme;
use crate::theme::tailwind as tw;
use crate::ui::{
    Button, ButtonSize, ButtonVariant, Icon, Menu, MenuAlign, MenuEntry, MenuItem, spinner,
    tabular_nums,
};

/// `actionLabel`
pub(crate) fn action_label(action: &DockAction, request_label: &str, cx: &App) -> SharedString {
    let args = Args::default().with("requestLabel", request_label);
    match (action.id, action.mode) {
        (DockActionId::SyncBase, _) | (_, Some(DockRunMode::SyncBase)) => {
            cx.t("composer.executionDock.actions.syncBase")
        }
        (DockActionId::Pull, _) | (_, Some(DockRunMode::Pull)) => {
            cx.t("composer.executionDock.actions.pull")
        }
        (DockActionId::CreateDraftPr, _) => {
            cx.t_with("composer.executionDock.actions.createDraft", &args)
        }
        (_, Some(DockRunMode::Commit)) => cx.t("composer.executionDock.actions.commit"),
        (_, Some(DockRunMode::Mode(mode))) => cx.t_with(
            &commit_translation_key(mode, CommitButtonStatus::Idle),
            &args,
        ),
        (_, None) => cx.t("composer.executionDock.actions.git"),
    }
}

pub enum DeliveryButtonsEvent {
    /// "Revisar mudanças da tarefa": the code column on "Mudanças".
    ReviewChanges,
    /// A step of the menu, for the code column to run.
    Run(DockAction),
    /// "Entregar os N projetos…": every project waiting, reviewed first.
    DeliverProjects,
    /// "Pedir revisão ao Revisor": this agent called in the task.
    AskReviewer(String),
}

/// The two buttons; nothing without a task's checkout.
#[derive(Default)]
pub struct DeliveryButtons {
    pub controls: Option<DockControls>,
}

impl EventEmitter<DeliveryButtonsEvent> for DeliveryButtons {}

impl DeliveryButtons {
    pub fn set(&mut self, controls: Option<DockControls>, cx: &mut Context<Self>) {
        if self.controls != controls {
            self.controls = controls;
            cx.notify();
        }
    }
}

impl Render for DeliveryButtons {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.buttons(cx) {
            Some(buttons) => buttons,
            None => div().into_any_element(),
        }
    }
}

impl DeliveryButtons {
    fn buttons(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let controls = self.controls.clone()?;
        let colors = cx.theme().colors.clone();
        let (additions, deletions) = controls.status.counts();
        let loading_counts = controls.status == DockStatus::Loading;
        // Nothing changed: no "0" to click into an empty list; the code
        // column's own button still opens the files.
        let changed = loading_counts || additions > 0 || deletions > 0;
        let count: AnyElement = if loading_counts {
            spinner("header-review-loading", 12.0).into_any_element()
        } else if additions > 0 || deletions > 0 {
            div()
                .flex()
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
                            .ml(px(4.0))
                            .text_color(colors.destructive)
                            .child(format!("−{deletions}")),
                    )
                })
                .into_any_element()
        } else {
            gpui::Empty.into_any_element()
        };
        let review = Button::new("header-review-changes")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .height(32.0)
            .padding_x(8.0)
            .text_size(11.0)
            .muted()
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DeliveryButtonsEvent::ReviewChanges)))
            .child(Icon::new("file-diff").size(14.0).stroke(1.8))
            .child(count);
        let primary = controls
            .actions
            .first()
            .map(|action| action_label(action, controls.request_label, cx))
            .unwrap_or_else(|| cx.t("composer.executionDock.actions.git"));
        let (busy, loading) = (controls.busy, controls.loading);
        let project = controls.project.as_ref().map(glyph);
        let trigger = move |_open: bool| {
            div()
                .max_w(px(if project.is_some() { 200.0 } else { 176.0 }))
                .child(
                    Button::new("header-delivery")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .height(32.0)
                        .padding_x(10.0)
                        .text_size(11.0)
                        .disabled(loading)
                        .when(busy, |button| {
                            button.child(spinner("header-delivery-busy", 12.0))
                        })
                        .children(project)
                        .child(div().min_w_0().truncate().child(primary.clone()))
                        .child(Icon::new("chevron-down").size(12.0)),
                )
                .into_any_element()
        };
        let menu = delivery_menu("header-delivery-menu", &controls, trigger, cx)
            .align(MenuAlign::End)
            .min_width(256.0);
        Some(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(6.0))
                .when(changed, |row| row.child(review))
                .child(menu)
                .into_any_element(),
        )
    }
}

/// The project whose steps these are.
fn glyph(project: &DockProject) -> ProjectGlyph {
    ProjectGlyph::new(
        project.icon.as_deref(),
        project.color.as_deref(),
        Some(&project.seed),
    )
    .size(GlyphSize::Tiny)
}

/// "Ações git": every step, the next one in bold; a pick goes out from `T`
/// as `Run` (the header's button and the details card share it). Under
/// them, the team's reviewer, with why it waits.
pub(crate) fn delivery_menu<T: EventEmitter<DeliveryButtonsEvent>>(
    id: &'static str,
    controls: &DockControls,
    trigger: impl FnOnce(bool) -> AnyElement + 'static,
    cx: &mut Context<T>,
) -> Menu {
    let title = cx.t("composer.executionDock.actions.title");
    let project = controls.project.clone();
    let batch = controls.batch.map(|count| {
        cx.t_with(
            "codeColumn.projects.deliverMenu",
            &Args::count(count as i64),
        )
    });
    let labels: Vec<SharedString> = controls
        .actions
        .iter()
        .map(|action| action_label(action, controls.request_label, cx))
        .collect();
    let view = cx.entity().downgrade();
    let actions = controls.actions.clone();
    let reviewer = controls.reviewer.clone().map(|ask| {
        let label = cx.t_with(
            "agents.call.askReview",
            &Args::default().with("agent", ask.name.clone()),
        );
        let reason = ask.blocked.map(|key| cx.t(key));
        (ask, label, reason)
    });
    Menu::dropdown(id, trigger, move |_, _| {
        let mut entries = vec![match &project {
            Some(project) => MenuEntry::Heading {
                leading: glyph(project).into_any_element(),
                label: format!("{title} · {}", project.name).into(),
            },
            None => MenuEntry::Label(title.clone()),
        }];
        for (action, text) in actions.iter().zip(&labels) {
            let view = view.clone();
            let picked = *action;
            entries.push(
                MenuItem::new(text.clone(), move |_, cx| {
                    let _ = view.update(cx, |_, cx| cx.emit(DeliveryButtonsEvent::Run(picked)));
                })
                .disabled(action.disabled)
                .emphasized(action.primary)
                .into(),
            );
        }
        if let Some((ask, label, reason)) = &reviewer {
            let view = view.clone();
            let agent = ask.agent_id.clone();
            let mut item = MenuItem::new(label.clone(), move |_, cx| {
                let _ = view.update(cx, |_, cx| {
                    cx.emit(DeliveryButtonsEvent::AskReviewer(agent.clone()))
                });
            })
            .leading(crate::agent::AgentAvatarView::new(
                SharedString::from(format!("{id}-reviewer")),
                &ask.avatar,
                None,
                16.0,
            ))
            .disabled(reason.is_some());
            if let Some(reason) = reason {
                item = item.detail(reason.clone());
            }
            entries.push(MenuEntry::Separator);
            entries.push(item.into());
        }
        if let Some(label) = &batch {
            let view = view.clone();
            entries.push(MenuEntry::Separator);
            entries.push(
                MenuItem::new(label.clone(), move |_, cx| {
                    let _ = view.update(cx, |_, cx| cx.emit(DeliveryButtonsEvent::DeliverProjects));
                })
                .into(),
            );
        }
        entries
    })
}
