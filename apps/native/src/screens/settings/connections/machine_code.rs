//! "Contas de código dos seus projetos" and "Programas do GitHub e do
//! GitLab" in "Preparar a VPS" (`docs/mockups/contas-de-codigo.html`,
//! screen 2, local): one row per host this Mac's projects are on.

use crate::i18n::{heard, say};
use gpui::{AnyElement, Context, SharedString, Window, div, prelude::*, px};

use super::super::{Settings, SettingsEvent};
use super::machine_ready::{Check, item, texts};
use crate::data::machine_prepare::{Extras, ProgramsStep};
use crate::data::machine_ready::{CodeAction, CodeRow, Mark};
use crate::screens::code_accounts::Ask;
use crate::screens::code_accounts::parts::{forge_icon, mark};
use crate::ui::{Button, ButtonSize, ButtonVariant};

impl Settings {
    pub(super) fn code_row(
        &self,
        machine_id: &str,
        row: &CodeRow,
        strong: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let button = row.action.map(|action| {
            let (id, row) = (machine_id.to_string(), row.clone());
            Button::new(SharedString::from(format!("machine-ready-{}", row.host)))
                .variant(if strong {
                    ButtonVariant::Default
                } else {
                    ButtonVariant::Outline
                })
                .size(ButtonSize::Xs)
                .text_size(11.5)
                .on_click(cx.listener(move |settings, _, window, cx| {
                    settings.code_action(&id, action, &row, window, cx)
                }))
                .child(match action {
                    CodeAction::Carry => say("machines.ready.carry"),
                    CodeAction::SignIn => say("machines.common.signIn"),
                    CodeAction::See => say("machines.ready.see"),
                })
        });
        let selector = format!("machine-ready-row-{}", row.host);
        let done = match row.mark {
            Mark::Done => Check::Done,
            Mark::Todo => Check::Todo,
            Mark::Skip => Check::Skip,
        };
        div()
            .debug_selector(move || selector.clone())
            .flex()
            .items_center()
            .gap(px(10.0))
            .py(px(7.0))
            .min_h(px(41.0))
            .child(super::machine_ready::check(&done, cx))
            .child(mark(forge_icon(row.forge), cx))
            .child(texts(row.host.clone(), row.detail.clone(), false, cx))
            .children(button.map(|button| div().flex_none().child(button)))
            .into_any_element()
    }

    fn code_action(
        &mut self,
        machine_id: &str,
        action: CodeAction,
        row: &CodeRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            CodeAction::Carry => self.carry_code_accounts(machine_id, cx),
            CodeAction::SignIn => self.sign_in_to_code(
                Some(machine_id.to_string()),
                Ask::Host(row.forge, row.host.clone()),
                window,
                cx,
            ),
            CodeAction::See => {
                self.close_ready_sheet(cx);
                cx.emit(SettingsEvent::CodeAccountsOnMachine(machine_id.to_string()));
            }
        }
    }

    pub(super) fn programs_item(
        &self,
        machine_id: &str,
        step: &ProgramsStep,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (mark, button) = match step {
            ProgramsStep::Installed => (Check::Done, None),
            ProgramsStep::Waiting | ProgramsStep::Installing => (
                Check::Running("machine-ready-programs-running".into()),
                None,
            ),
            ProgramsStep::Missing => (
                Check::Todo,
                Some((ButtonVariant::Outline, say("machines.common.install"))),
            ),
            ProgramsStep::Failed { .. } => (
                Check::Todo,
                Some((ButtonVariant::Ghost, say("machines.common.retry"))),
            ),
        };
        let detail = match step {
            ProgramsStep::Failed { message } => heard(message),
            _ => say("machines.ready.officialVersions"),
        };
        let button = button.map(|(variant, label)| {
            let id = machine_id.to_string();
            Button::new("machine-ready-programs")
                .variant(variant)
                .size(ButtonSize::Xs)
                .text_size(11.5)
                .on_click(cx.listener(move |settings, _, _, cx| {
                    let extras = Extras {
                        programs: true,
                        ..Extras::default()
                    };
                    settings.ask_prepare(&id, Vec::new(), None, extras, cx)
                }))
                .child(label)
                .into_any_element()
        });
        div()
            .debug_selector(|| "machine-ready-programs-row".into())
            .child(item(
                mark,
                say("machines.ready.codePrograms"),
                detail,
                button,
                cx,
            ))
            .into_any_element()
    }
}
