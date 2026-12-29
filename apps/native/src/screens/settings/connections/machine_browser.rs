//! "Navegador das tarefas" in "Preparar a VPS" (`docs/mockups/
//! navegador-liberar.html`, local), last of "Só você pode fazer": "Liberar"
//! enters the machine as `root` with this Mac's key; when the machine
//! refuses it, the row asks for the administrator and the password, used
//! once and never kept.

use crate::i18n::say;
use std::collections::HashMap;

use gpui::{AnyElement, Context, Entity, FontWeight, Window, div, prelude::*, px};

use super::super::Settings;
use super::machine_ready::{Check, check};
use crate::data::machine_browser::{Allow, BrowserStep, Look, after_refusal, words};
use crate::data::machine_prepare::Extras;
use crate::theme::ActiveTheme;
use crate::ui::text_input::TextInput;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon};

const ADMIN: &str = "root";

/// What this Mac is doing about each machine's browser.
#[derive(Default)]
pub(in crate::screens::settings) struct BrowserAllows {
    by_machine: HashMap<String, Allow>,
    /// The administrator and the password, made at the first "Liberar" and
    /// shown once the machine refuses this Mac's key.
    form: Option<Form>,
}

struct Form {
    machine_id: String,
    user: Entity<TextInput>,
    password: Entity<TextInput>,
}

/// Like the sheet's other rows, but what is under the title wraps instead
/// of being cut: it carries the machine's name, of any length, and the
/// reason it did not go.
fn texts(title: &str, detail: String, cx: &gpui::App) -> gpui::Div {
    let colors = &cx.theme().colors;
    div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .truncate()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .child(title.to_string()),
        )
        .child(
            div()
                .debug_selector(|| "machine-ready-browser-detail".into())
                .text_size(px(11.0))
                .text_color(colors.muted_foreground)
                .child(detail),
        )
}

impl Settings {
    fn browser_allow(&self, machine_id: &str) -> Allow {
        self.connections
            .machines
            .ready
            .browser
            .by_machine
            .get(machine_id)
            .cloned()
            .unwrap_or_default()
    }

    pub(super) fn browser_item(
        &self,
        machine_id: &str,
        machine: &str,
        step: &BrowserStep,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let allow = self.browser_allow(machine_id);
        let (look, title, detail) = words(machine, step, &allow);
        let mark = match look {
            Look::Done => Check::Done,
            Look::Todo => Check::Todo,
            Look::Running => Check::Running("machine-ready-browser-running".into()),
        };
        let asking =
            *step == BrowserStep::NeedsAdmin && matches!(allow, Allow::AsksPassword { .. });
        // Before it is allowed the button enters as administrator; after,
        // it asks the machine to download it.
        let button = match (step, &allow) {
            (BrowserStep::NeedsAdmin, Allow::Idle) => {
                Some((ButtonVariant::Outline, say("machines.browser.allow"), false))
            }
            (BrowserStep::NeedsAdmin, Allow::Failed(_)) => {
                Some((ButtonVariant::Ghost, say("machines.common.retry"), false))
            }
            (BrowserStep::Missing, _) => {
                Some((ButtonVariant::Outline, say("machines.common.install"), true))
            }
            (BrowserStep::Failed { .. }, _) => {
                Some((ButtonVariant::Ghost, say("machines.common.retry"), true))
            }
            _ => None,
        };
        let button = button.map(|(variant, label, download)| {
            let id = machine_id.to_string();
            Button::new("machine-ready-browser")
                .variant(variant)
                .size(ButtonSize::Xs)
                .text_size(11.5)
                .on_click(cx.listener(move |settings, _, window, cx| {
                    if download {
                        settings.download_browser(&id, cx);
                    } else {
                        settings.allow_browser(&id, false, window, cx);
                    }
                }))
                .child(label)
                .into_any_element()
        });
        let colors = cx.theme().colors.clone();
        let globe = div()
            .flex_none()
            .size(px(28.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(colors.border)
            .bg(colors.card)
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new("globe").size(14.0).color(colors.foreground));
        let row = div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .py(px(7.0))
            .when(asking, |row| row.pb(px(4.0)))
            .min_h(px(41.0))
            .child(check(&mark, cx))
            .child(globe)
            .child(texts(&title, detail, cx))
            .children(button);
        div()
            .debug_selector(|| "machine-ready-browser-row".into())
            .child(row)
            .when_some(
                asking.then(|| self.browser_form(machine_id, cx)).flatten(),
                |wrap, form| wrap.child(form),
            )
            .into_any_element()
    }

    /// The administrator and the password, under the row (state 3).
    fn browser_form(&self, machine_id: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let form = self.connections.machines.ready.browser.form.as_ref()?;
        if form.machine_id != machine_id {
            return None;
        }
        let colors = cx.theme().colors.clone();
        let field = |input: &Entity<TextInput>, selector: &'static str| {
            div()
                .debug_selector(move || selector.into())
                .flex()
                .items_center()
                .h(px(28.0))
                .px(px(8.0))
                .rounded(px(7.0))
                .border_1()
                .border_color(colors.input)
                .bg(colors.background)
                .text_size(px(12.0))
                .child(input.clone())
        };
        let id = machine_id.to_string();
        Some(
            div()
                .pl(px(66.0))
                .pb(px(9.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .gap(px(6.0))
                        .child(
                            div()
                                .w(px(70.0))
                                .child(field(&form.user, "machine-ready-browser-user")),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(field(&form.password, "machine-ready-browser-password")),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.0))
                                .text_color(colors.muted_foreground)
                                .child(say("machines.browser.usedOnce")),
                        )
                        .child(
                            Button::new("machine-ready-browser-password-allow")
                                .size(ButtonSize::Xs)
                                .text_size(11.5)
                                .on_click(cx.listener(move |settings, _, window, cx| {
                                    settings.allow_browser(&id, true, window, cx)
                                }))
                                .child(say("machines.browser.allow")),
                        ),
                )
                .into_any_element(),
        )
    }

    /// "Liberar": with this Mac's key, or with what the form says.
    fn allow_browser(
        &mut self,
        machine_id: &str,
        with_password: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(api) = self.general.api() else {
            return;
        };
        let allows = &mut self.connections.machines.ready.browser;
        if matches!(
            allows.by_machine.get(machine_id),
            Some(Allow::Allowing { .. })
        ) {
            return;
        }
        if allows
            .form
            .as_ref()
            .is_none_or(|form| form.machine_id != machine_id)
        {
            let user = cx.new(|cx| TextInput::new(window, cx).with_placeholder(ADMIN));
            user.update(cx, |input, cx| input.set_text(ADMIN, cx));
            let password = cx.new(|cx| {
                TextInput::new(window, cx)
                    .with_placeholder(say("machines.browser.rootPassword"))
                    .masked()
            });
            allows.form = Some(Form {
                machine_id: machine_id.to_string(),
                user,
                password,
            });
        }
        let (user, password) = match (&allows.form, with_password) {
            (Some(form), true) => {
                let user = form.user.read(cx).text().trim().to_string();
                let password = form.password.read(cx).text().to_string();
                if password.is_empty() {
                    return;
                }
                (
                    if user.is_empty() {
                        ADMIN.to_string()
                    } else {
                        user
                    },
                    Some(password),
                )
            }
            _ => (ADMIN.to_string(), None),
        };
        allows.by_machine.insert(
            machine_id.to_string(),
            Allow::Allowing { user: user.clone() },
        );
        cx.notify();
        let id = machine_id.to_string();
        cx.spawn(async move |this, cx| {
            let typed = password.is_some();
            let (asked, secret, target) = (user.clone(), password, id.clone());
            let answer = cx
                .background_executor()
                .spawn(async move {
                    api.allow_machine_browser(&target, Some(&asked), secret.as_deref())
                })
                .await;
            let _ = this.update(cx, |settings, cx| {
                let allows = &mut settings.connections.machines.ready.browser;
                match answer {
                    Ok(()) => {
                        allows.by_machine.remove(&id);
                        // The password goes with the form.
                        if allows
                            .form
                            .as_ref()
                            .is_some_and(|form| form.machine_id == id)
                        {
                            allows.form = None;
                        }
                        // Allowed: the machine downloads it right away.
                        settings.set_prepare_browser(&id, BrowserStep::Missing);
                        settings.download_browser(&id, cx);
                    }
                    Err(error) => {
                        allows
                            .by_machine
                            .insert(id.clone(), after_refusal(&error, &user, typed));
                        if let Some(form) =
                            allows.form.as_ref().filter(|form| form.machine_id == id)
                        {
                            form.password.update(cx, |input, cx| input.set_text("", cx));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// "Instalar", "Tentar de novo", and right after "Liberar": the machine
    /// downloads its browser in the same queue as the agents.
    fn download_browser(&mut self, machine_id: &str, cx: &mut Context<Self>) {
        self.ask_prepare(
            machine_id,
            Vec::new(),
            None,
            Extras {
                browser: true,
                ..Extras::default()
            },
            cx,
        );
    }
}
