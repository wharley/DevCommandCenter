//! Testes: where a test account, or what was decided of an environment, is
//! kept — this Mac, and each machine that has the project
//! (`docs/mockups/testar-na-vps-e-no-celular.html`, 1, local). Nothing goes
//! by itself: the person sends, updates and removes, a machine at a time,
//! and sees what goes before it does.

use dcc_infra::test_accounts::is_local_site;
use gpui::{AnyElement, Context, FontWeight, Hsla, SharedString, div, prelude::*, px};

use super::Skills;
use super::testing_form::label;
use crate::data::task_place::TaskPlace;
use crate::data::test_copies::{Copy, CopyKind, MachineCopies, ProjectOf, TestCopies};
use crate::i18n::{Args, Translate};
use crate::theme::tailwind as tw;
use crate::theme::{ActiveTheme, Appearance};
use crate::ui::{
    Button, ButtonSize, ButtonVariant, Dialog, Icon, Toaster, dialog_header, spinner,
};

/// What is about to go, for the person to see first.
#[derive(Clone)]
pub(super) struct Sending {
    kind: CopyKind,
    name: String,
    machine: MachineCopies,
}

#[derive(Default)]
pub(super) struct Copies {
    pub read: TestCopies,
    asking: Option<Sending>,
    /// The machine being written to.
    busy: Option<String>,
    _read: Option<gpui::Task<()>>,
}

impl Skills {
    /// The project as this Mac knows it; none when only a machine has it.
    fn project_here(&self) -> Option<ProjectOf> {
        if self.keeps_accounts() {
            return self.task.clone().map(ProjectOf::Task);
        }
        self.project
            .clone()
            .filter(|root| TaskPlace::machine_of(root).is_none() && self.task.is_some())
            .map(ProjectOf::Folder)
    }

    /// The machine of the task on the page.
    pub(super) fn copy_here(&self, kind: CopyKind, name: &str) -> Copy {
        let machine = self.root.as_deref().and_then(TaskPlace::machine_of);
        self.copies
            .read
            .machines
            .iter()
            .find(|one| Some(&one.id) == machine.as_ref())
            .map_or(Copy::None, |one| one.of(kind, name))
    }

    pub(super) fn read_copies(&mut self, cx: &mut Context<Self>) {
        let testing = &self.testing.testing;
        let accounts = testing.accounts.clone();
        let environments: Vec<String> = testing
            .environments
            .iter()
            .map(|environment| environment.name.clone())
            .collect();
        let wanted = !(accounts.is_empty() && environments.is_empty());
        let (Some(project), Some(api)) = (
            self.project_here().filter(|_| wanted),
            self.api.clone(),
        ) else {
            self.copies.read = Default::default();
            return;
        };
        self.copies._read = Some(cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { api.test_copies(&project, &accounts, &environments) })
                .await;
            let _ = this.update(cx, |skills, cx| {
                skills.copies.read = read.unwrap_or_default();
                skills.copies.busy = None;
                cx.notify();
            });
        }));
    }

    fn copy(&mut self, what: Sending, send: bool, cx: &mut Context<Self>) {
        let (Some(project), Some(api)) = (self.project_here(), self.api.clone()) else {
            return;
        };
        if self.copies.busy.is_some() {
            return;
        }
        self.copies.asking = None;
        self.copies.busy = Some(what.machine.id.clone());
        cx.notify();
        let args = Args::default()
            .with("name", what.name.clone())
            .with("machine", what.machine.name.clone());
        let done = cx.t_with(
            if send { "skills.testing.copy.sentTo" } else { "skills.testing.copy.removed" },
            &args,
        );
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    api.copy_to_machine(&project, &what.machine.id, what.kind, &what.name, send)
                })
                .await;
            let _ = this.update(cx, |skills, cx| {
                match result {
                    Ok(()) => Toaster::success(done, cx),
                    Err(error) => {
                        let fallback = Translate::t(&**cx, "skills.testing.copy.error");
                        Toaster::error(super::message(&error, fallback), cx);
                    }
                }
                skills.copies.busy = None;
                skills.read_copies(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Where it is kept: this Mac and the machines with the project.
    pub(super) fn copy_rows(
        &self,
        kind: CopyKind,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let machines = self.copies.read.machines.clone();
        if machines.is_empty() {
            return None;
        }
        let edge = crate::ui::surface_edge(cx.theme());
        let good = shade(tw::EMERALD_600.hsla(), tw::EMERALD_400.hsla(), cx);
        let here = row("laptop", cx.t("skills.testing.copy.here"), None, cx).child(
            div()
                .flex_none()
                .text_color(good)
                .child(cx.t("skills.testing.copy.kept")),
        );
        let mut rows = vec![here.into_any_element()];
        for machine in machines {
            rows.push(self.machine_row(kind, name, machine, cx));
        }
        Some(
            div()
                .child(label(cx.t("skills.testing.copy.where")))
                .child(
                    div()
                        .debug_selector(|| "testing-copies".into())
                        .mt(px(6.0))
                        .rounded(px(10.0))
                        .border_1()
                        .border_color(edge)
                        .children(rows.into_iter().enumerate().map(|(index, row)| {
                            div()
                                .when(index > 0, |line| line.border_t_1().border_color(edge))
                                .child(row)
                        })),
                )
                .into_any_element(),
        )
    }

    fn machine_row(
        &self,
        kind: CopyKind,
        name: &str,
        machine: MachineCopies,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let copy = machine.of(kind, name);
        let muted = cx.theme().colors.muted_foreground;
        let (text, color) = if machine.old {
            ("skills.testing.copy.old", muted)
        } else {
            match (copy, machine.online) {
                (Copy::None, false) => ("skills.testing.copy.away", muted),
                (_, false) => ("skills.testing.copy.sentAway", muted),
                (Copy::Sent, _) => (
                    "skills.testing.copy.sent",
                    shade(tw::EMERALD_600.hsla(), tw::EMERALD_400.hsla(), cx),
                ),
                (Copy::Changed, _) => (
                    "skills.testing.copy.changed",
                    shade(tw::AMBER_700.hsla(), tw::AMBER_400.hsla(), cx),
                ),
                (Copy::None, _) if kind == CopyKind::Account => {
                    ("skills.testing.copy.noneAccount", muted)
                }
                (Copy::None, _) => ("skills.testing.copy.none", muted),
            }
        };
        let writing = self.copies.busy.as_deref() == Some(machine.id.as_str());
        let blocked = self.copies.busy.is_some() || self.busy || !machine.online || machine.old;
        let what = Sending {
            kind,
            name: name.to_string(),
            machine: machine.clone(),
        };
        let button = |id: &str, variant: ButtonVariant, key: &str, cx: &Context<Self>| {
            Button::new(SharedString::from(format!("{id}-{}", machine.id)))
                .variant(variant)
                .size(ButtonSize::Sm)
                .disabled(blocked)
                .child(cx.t(key))
        };
        let mut actions = div().flex().flex_none().items_center().gap(px(6.0));
        if writing {
            actions = actions.child(spinner("testing-copy-busy", 13.0));
        }
        if copy == Copy::None {
            let what = what.clone();
            actions = actions.child(
                button("testing-send", ButtonVariant::Outline, "skills.testing.copy.send", cx)
                    .on_click(cx.listener(move |skills, _, _, cx| {
                        skills.copies.asking = Some(what.clone());
                        cx.notify();
                    })),
            );
        } else {
            if copy == Copy::Changed {
                let what = what.clone();
                actions = actions.child(
                    button("testing-update", ButtonVariant::Outline, "skills.testing.copy.update", cx)
                        .on_click(cx.listener(move |skills, _, _, cx| {
                            skills.copy(what.clone(), true, cx)
                        })),
                );
            }
            actions = actions.child(
                button("testing-remove", ButtonVariant::Ghost, "skills.testing.copy.remove", cx)
                    .on_click(cx.listener(move |skills, _, _, cx| {
                        skills.copy(what.clone(), false, cx)
                    })),
            );
        }
        let about = div().text_color(color).child(cx.t(text)).into_any_element();
        row("server", machine.name.clone().into(), Some(about), cx)
            .child(actions)
            .into_any_element()
    }

    /// What goes, line by line.
    fn goes(&self, what: &Sending, cx: &Context<Self>) -> Vec<SharedString> {
        let mut lines = Vec::new();
        match what.kind {
            CopyKind::Account => {
                let Some(account) = self.kept_account(&what.name) else {
                    return lines;
                };
                lines.push(cx.t(if account.has_totp {
                    "skills.testing.copy.goesTotp"
                } else {
                    "skills.testing.copy.goes"
                }));
                let mut sites: Vec<String> = account
                    .sites
                    .iter()
                    .map(|site| {
                        let scheme = if is_local_site(site) { "http://" } else { "https://" };
                        site.strip_prefix(scheme).unwrap_or(site).to_string()
                    })
                    .collect();
                if self.tests_deploys().is_some() {
                    sites.push(cx.t("skills.testing.sitesDeploys").to_string());
                }
                lines.push(cx.t_with(
                    "skills.testing.copy.goesSites",
                    &Args::default().with("sites", sites.join(", ")),
                ));
            }
            CopyKind::Environment => {
                let Some(kept) = self.environment_summary(&what.name) else {
                    return lines;
                };
                if !kept.header.is_empty() {
                    lines.push(cx.t_with(
                        "skills.testing.copy.goesHeader",
                        &Args::default().with("header", kept.header.clone()),
                    ));
                }
                if kept.unasked {
                    lines.push(cx.t("skills.testing.copy.goesUnasked"));
                }
            }
        }
        lines
    }

    pub(super) fn send_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let what = self.copies.asking.clone()?;
        let args = Args::default()
            .with("name", what.name.clone())
            .with("machine", what.machine.name.clone());
        let title = cx.t_with("skills.testing.copy.ask", &args);
        let about = cx.t(match what.kind {
            CopyKind::Account => "skills.testing.copy.askAccount",
            CopyKind::Environment => "skills.testing.copy.askEnvironment",
        });
        let lines = self.goes(&what, cx).into_iter().map(|line| {
            div()
                .flex()
                .items_start()
                .gap(px(9.0))
                .child(div().flex_none().mt(px(2.0)).child(Icon::new("check").size(14.0)))
                .child(div().flex_1().min_w_0().child(line))
        });
        let amber = shade(tw::AMBER_700.hsla(), tw::AMBER_400.hsla(), cx);
        let warning = div()
            .flex()
            .items_start()
            .gap(px(9.0))
            .px(px(11.0))
            .py(px(9.0))
            .rounded(px(9.0))
            .bg(amber.opacity(0.12))
            .text_size(px(12.5))
            .child(
                div()
                    .flex_none()
                    .mt(px(2.0))
                    .child(Icon::new("triangle-alert").size(14.0).color(amber)),
            )
            .child(div().flex_1().min_w_0().child(cx.t(match what.kind {
                CopyKind::Account => "skills.testing.copy.warnAccount",
                CopyKind::Environment => "skills.testing.copy.warnEnvironment",
            })));
        let this = cx.entity().downgrade();
        Some(
            Dialog::new("testing-send-dialog", move |_, cx| {
                let _ = this.update(cx, |skills, cx| {
                    skills.copies.asking = None;
                    cx.notify();
                });
            })
            .max_width(460.0)
            .child(
                div()
                    .debug_selector(|| "testing-send-dialog".into())
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .text_size(px(13.0))
                    .line_height(px(19.0))
                    .child(dialog_header(title, Some(about), cx))
                    .child(div().flex().flex_col().gap(px(7.0)).children(lines))
                    .child(warning)
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                Button::new("testing-send-cancel")
                                    .variant(ButtonVariant::Ghost)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|skills, _, _, cx| {
                                        skills.copies.asking = None;
                                        cx.notify();
                                    }))
                                    .child(cx.t("skills.testing.copy.cancel")),
                            )
                            .child(
                                Button::new("testing-send-confirm")
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(move |skills, _, _, cx| {
                                        skills.copy(what.clone(), true, cx)
                                    }))
                                    .child(cx.t("skills.testing.copy.confirm")),
                            ),
                    ),
            )
            .into_any_element(),
        )
    }

    #[cfg(test)]
    pub(super) fn show_copies(&mut self, read: TestCopies, asking: Option<(CopyKind, &str)>) {
        self.copies.asking = asking.map(|(kind, name)| Sending {
            kind,
            name: name.into(),
            machine: read.machines[0].clone(),
        });
        self.copies.read = read;
    }
}

fn shade(light: Hsla, dark: Hsla, cx: &gpui::App) -> Hsla {
    if cx.theme().appearance == Appearance::Dark { dark } else { light }
}

/// An icon, a name that wraps, and what is said of it under it.
fn row(
    icon: &'static str,
    name: SharedString,
    about: Option<AnyElement>,
    cx: &gpui::App,
) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .px(px(13.0))
        .py(px(9.0))
        .text_size(px(12.5))
        .line_height(px(18.0))
        .child(
            div().flex_none().child(
                Icon::new(icon)
                    .size(15.0)
                    .color(cx.theme().colors.muted_foreground),
            ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::MEDIUM).child(name))
                .children(about),
        )
}
