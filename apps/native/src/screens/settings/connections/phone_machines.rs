//! What "Dispositivos pareados" says of the machines (the approved mockup,
//! `docs/mockups/celular-direto-na-maquina.html`): the ones a phone also
//! reaches by itself, and the phones revoked here that a machine out of
//! reach has not been told about.

use crate::i18n::{say, say_with};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};

use super::super::Settings;
use crate::data::remote_access::{Leaving, relative};
use crate::theme::ActiveTheme;

/// A machine takes or drops a phone by itself, seconds or days later.
const EVERY: Duration = Duration::from_secs(10);

/// "A", "A e B", "A, B e C".
fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => say_with(
            "machines.phone.listed",
            &[("rest", &first.join(", ")), ("last", &last)],
        ),
    }
}

fn pending(machines: &[String]) -> String {
    let key = if machines.len() > 1 {
        "machines.phone.pendingMany"
    } else {
        "machines.phone.pendingOne"
    };
    say_with(key, &[("names", &listed(machines))])
}

fn small(text: String, cx: &gpui::App) -> gpui::Div {
    div()
        .text_size(px(10.0))
        .text_color(cx.theme().colors.muted_foreground)
        .child(text)
}

/// Under a phone's name: the machines it reaches with this computer off.
pub(super) fn direct_line(machines: &[String], cx: &gpui::App) -> Option<AnyElement> {
    (!machines.is_empty()).then(|| {
        small(
            say_with("machines.phone.direct", &[("names", &listed(machines))]),
            cx,
        )
        .debug_selector(|| "settings-device-direct".into())
        .mt(px(2.0))
        .into_any_element()
    })
}

/// A phone already revoked here, until its machines know.
pub(super) fn leaving_row(phone: &Leaving, now: DateTime<Utc>, cx: &gpui::App) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let when = |at: Option<&str>| {
        div()
            .flex_1()
            .flex_basis(px(0.0))
            .px(px(12.0))
            .py(px(10.0))
            .text_color(colors.muted_foreground)
            .child(relative(at, now))
    };
    div()
        .debug_selector(|| "settings-device-leaving".into())
        .flex()
        .items_center()
        .border_t_1()
        .border_color(colors.border.opacity(0.4))
        .child(
            div()
                .flex_grow(2.0)
                .flex_basis(px(0.0))
                .min_w_0()
                // Under the names above, past their icon.
                .pl(px(34.0))
                .pr(px(12.0))
                .py(px(10.0))
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.foreground.opacity(0.6))
                        .child(phone.device_name.clone()),
                )
                .child(small(pending(&phone.machines), cx)),
        )
        .child(when(phone.last_used_at.as_deref()))
        .child(when(Some(&phone.created_at)))
        .child(
            div()
                .w(px(96.0))
                .flex()
                .justify_end()
                .px(px(12.0))
                .text_color(colors.muted_foreground)
                .child(say("machines.phone.revoked")),
        )
        .into_any_element()
}

impl Settings {
    /// Reads the phones again now and then, without the spinner.
    pub(super) fn poll_phone_machines(&mut self, cx: &mut Context<Self>) {
        let connections = &mut self.connections;
        if connections.loading
            || connections.revoking.is_some()
            || connections
                .phones_read
                .is_some_and(|at| at.elapsed() < EVERY)
        {
            return;
        }
        connections.phones_read = Some(Instant::now());
        let Some(api) = self.connections_api() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { api.paired_devices() })
                .await;
            let _ = this.update(cx, |settings, cx| {
                // A revoke or a refresh since then reads its own.
                if settings.connections.loading || settings.connections.revoking.is_some() {
                    return;
                }
                if let Ok(phones) = read
                    && settings.connections.phones != phones
                {
                    settings.connections.phones = phones;
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pending_revocation_names_every_machine_it_waits_for() {
        let names = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(
            pending(&names(&["Servidor"])),
            "Revogado aqui. Falta avisar a Servidor, que está fora do ar."
        );
        assert_eq!(
            pending(&names(&["A", "B", "C"])),
            "Revogado aqui. Falta avisar a A, B e C, que estão fora do ar."
        );
    }
}
