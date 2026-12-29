//! What "Adicionar servidor" draws (mockup E1, screens 2 and 3): the form,
//! with `~/.ssh/config`'s names under the address and the requirements at
//! its foot, and the steps card in each of its ends — the key to confirm,
//! running, failed ("Nada foi mudado"), installed but not paired, ready.

use crate::i18n::{heard, say, say_with};
use gpui::{AnyElement, Context, FontWeight, Hsla, SharedString, div, prelude::*, px};

use super::super::Settings;
use super::servers::Adding;
use super::view::card;
use crate::data::servers::{HostTrust, JobStep, ServerCheck, ServerJob};
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, Switch, spinner};

/// The steps in the order they run, with what the card calls them.
const STEPS: [(&str, &str); 6] = [
    ("connect", "machines.server.stepConnect"),
    ("probe", "machines.server.stepProbe"),
    ("user", "machines.server.stepUser"),
    ("engine", "machines.server.stepEngine"),
    ("service", "machines.server.stepService"),
    ("pair", "machines.server.stepPair"),
];

const REQUIREMENTS: &str = "machines.server.needs";

/// How a step row reads.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Done,
    Running,
    Failed,
    Waiting,
}

fn label(step: &str) -> String {
    say(STEPS
        .iter()
        .find(|(id, _)| *id == step)
        .map_or("machines.server.step", |(_, label)| label))
}

/// The rows a job shows: "Conectando" done, its steps, then the ones still
/// to come while it runs.
fn rows(job: &ServerJob) -> Vec<(String, Mark, Option<String>, Option<u64>)> {
    let mut out = vec![("connect".to_string(), Mark::Done, None, None)];
    for JobStep {
        step,
        state,
        detail,
        seconds,
    } in &job.steps
    {
        let mark = match state.as_str() {
            "done" => Mark::Done,
            "failed" => Mark::Failed,
            _ => Mark::Running,
        };
        out.push((step.clone(), mark, detail.clone(), *seconds));
    }
    if job.running() {
        for (id, _) in STEPS.iter().skip(1) {
            if !out.iter().any(|(step, ..)| step == id) {
                out.push((id.to_string(), Mark::Waiting, None, None));
            }
        }
    }
    out
}

fn field_label(text: String, muted: Hsla) -> AnyElement {
    div()
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(muted)
        .child(text)
        .into_any_element()
}

impl Settings {
    fn input_box(&self, input: AnyElement, cx: &mut Context<Self>) -> gpui::Div {
        let colors = cx.theme().colors.clone();
        div()
            .min_w_0()
            .rounded(px(8.0))
            .border_1()
            .border_color(colors.border)
            .bg(colors.background)
            .px(px(10.0))
            .py(px(7.0))
            .text_size(px(13.0))
            .child(input)
    }

    /// Screen 2: the form.
    pub(super) fn server_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let mono = cx.theme().fonts.mono.clone();
        let servers = &self.connections.servers;
        let typed = servers.address.read(cx).text().to_string();
        let suggestions = servers.suggestions(&typed);
        let ready = !typed.trim().is_empty();
        let use_key = servers.use_key;
        let entity = cx.entity().downgrade();
        let address = self
            .input_box(servers.address.clone().into_any_element(), cx)
            .flex_1()
            .debug_selector(|| "server-address".into());
        let port = self
            .input_box(servers.port.clone().into_any_element(), cx)
            .w(px(64.0))
            .flex_none();
        let hosts = (!suggestions.is_empty()).then(|| {
            div()
                .debug_selector(|| "server-ssh-hosts".into())
                .mt(px(6.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(colors.border.opacity(0.6))
                .child(
                    div()
                        .px(px(10.0))
                        .pt(px(6.0))
                        .pb(px(2.0))
                        .text_size(px(11.0))
                        .text_color(colors.muted_foreground)
                        .child(say("machines.server.fromConfig")),
                )
                .children(suggestions.into_iter().map(|host| {
                    let shown = format!("{}@{}", host.user, host.host);
                    let alias = host.alias.clone();
                    div()
                        .id(SharedString::from(format!("server-ssh-host-{alias}")))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .px(px(10.0))
                        .py(px(5.0))
                        .cursor_pointer()
                        .hover(|row| row.bg(colors.muted.opacity(0.4)))
                        .on_click(cx.listener(move |settings, _, _, cx| {
                            settings.pick_ssh_host(host.clone(), cx)
                        }))
                        .child(div().text_size(px(13.0)).child(alias))
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_size(px(11.0))
                                .text_color(colors.muted_foreground)
                                .child(shown),
                        )
                }))
        });
        let secret: AnyElement = if use_key {
            div()
                .text_size(px(12.0))
                .text_color(colors.muted_foreground)
                .child(say("machines.server.withKey"))
                .into_any_element()
        } else {
            self.input_box(servers.password.clone().into_any_element(), cx)
                .debug_selector(|| "server-password".into())
                .into_any_element()
        };
        let error = servers.error.clone().map(|error| {
            let penalty = error.contains("não respondeu");
            div()
                .debug_selector(|| "server-error".into())
                .flex()
                .gap(px(8.0))
                .text_size(px(12.0))
                .line_height(px(18.0))
                .text_color(StateTone::Failed.text(cx.theme()))
                .child(Icon::new("circle-alert").size(14.0))
                .child(div().flex_1().min_w_0().child(if penalty {
                    say_with("machines.server.lockedOut", &[("error", &error)])
                } else {
                    heard(&error)
                }))
        });
        card(cx)
            .debug_selector(|| "server-form".into())
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(say("machines.server.add")),
                    )
                    .child(
                        div()
                            .mt(px(4.0))
                            .text_size(px(12.0))
                            .text_color(colors.muted_foreground)
                            .child(say("machines.server.hint")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(field_label(
                        say("machines.server.address"),
                        colors.muted_foreground,
                    ))
                    .child(div().flex().gap(px(8.0)).child(address).child(port))
                    .children(hosts),
            )
            .child(
                div()
                    .flex()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(field_label(
                                say("machines.server.user"),
                                colors.muted_foreground,
                            ))
                            .child(self.input_box(servers.user.clone().into_any_element(), cx)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(field_label(
                                say("machines.server.name"),
                                colors.muted_foreground,
                            ))
                            .child(self.input_box(servers.name.clone().into_any_element(), cx)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(field_label(
                                say("machines.server.password"),
                                colors.muted_foreground,
                            ))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(px(12.0))
                                    .text_color(colors.muted_foreground)
                                    .child(say("machines.server.useKey"))
                                    .child(Switch::new("server-use-key", use_key).on_toggle(
                                        move |on, _, cx| {
                                            let _ = entity.update(cx, |settings, cx| {
                                                settings.connections.servers.use_key = on;
                                                cx.notify();
                                            });
                                        },
                                    )),
                            ),
                    )
                    .child(secret)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(11.0))
                            .text_color(colors.muted_foreground)
                            .child(Icon::new("lock-keyhole").size(12.0))
                            .child(say("machines.server.passwordHint")),
                    ),
            )
            .children(error)
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        Button::new("server-connect")
                            .variant(ButtonVariant::Default)
                            .size(ButtonSize::Sm)
                            .text_size(12.0)
                            .disabled(!ready)
                            .on_click(cx.listener(|settings, _, _, cx| settings.connect_server(cx)))
                            .child(say("machines.server.connect")),
                    )
                    .child(
                        Button::new("server-cancel")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .text_size(12.0)
                            .on_click(cx.listener(|settings, _, _, cx| settings.close_server(cx)))
                            .child(say("machines.common.cancel")),
                    ),
            )
            .child(
                div()
                    .pt(px(12.0))
                    .border_t_1()
                    .border_color(colors.border.opacity(0.6))
                    .text_size(px(11.0))
                    .line_height(px(17.0))
                    .text_color(colors.muted_foreground)
                    .child(say(REQUIREMENTS)),
            )
            .into_any_element()
    }

    fn step_row(
        &self,
        step: &str,
        mark: Mark,
        detail: Option<String>,
        seconds: Option<u64>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let colors = &theme.colors;
        let icon: AnyElement = match mark {
            Mark::Done => Icon::new("check")
                .size(14.0)
                .color(StateTone::Done.text(&theme))
                .into_any_element(),
            Mark::Running => {
                spinner(SharedString::from(format!("server-step-{step}")), 14.0).into_any_element()
            }
            Mark::Failed => Icon::new("circle-alert")
                .size(14.0)
                .color(StateTone::Failed.text(&theme))
                .into_any_element(),
            Mark::Waiting => div()
                .size(px(6.0))
                .m(px(4.0))
                .rounded_full()
                .bg(colors.muted_foreground.opacity(0.4))
                .into_any_element(),
        };
        div()
            .debug_selector({
                let step = step.to_string();
                move || format!("server-step-{step}")
            })
            .flex()
            .items_start()
            .gap(px(10.0))
            .py(px(5.0))
            .child(div().flex_none().w(px(14.0)).pt(px(2.0)).child(icon))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(if mark == Mark::Waiting {
                                colors.muted_foreground
                            } else {
                                colors.foreground
                            })
                            .child(label(step)),
                    )
                    .children(detail.map(|detail| {
                        let detail = heard(&detail);
                        div()
                            .mt(px(2.0))
                            .text_size(px(12.0))
                            .line_height(px(17.0))
                            .text_color(if mark == Mark::Failed {
                                StateTone::Failed.text(&theme)
                            } else {
                                colors.muted_foreground
                            })
                            .child(detail)
                    })),
            )
            .children(seconds.map(|seconds| {
                div()
                    .flex_none()
                    .text_size(px(11.0))
                    .text_color(colors.muted_foreground)
                    .child(format!("{seconds} s"))
            }))
            .into_any_element()
    }

    /// The card's head: "Adicionando VPS Hostinger" and the address.
    fn steps_head(
        &self,
        title: String,
        address: String,
        stop: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .mt(px(2.0))
                            .font_family(cx.theme().fonts.mono.clone())
                            .text_size(px(11.0))
                            .text_color(colors.muted_foreground)
                            .child(address),
                    ),
            )
            .when(stop, |head| {
                head.child(
                    Button::new("server-stop")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .text_size(12.0)
                        .on_click(cx.listener(|settings, _, _, cx| settings.stop_server_job(cx)))
                        .child(say("machines.common.stop")),
                )
            })
            .into_any_element()
    }

    fn confirm_key(&self, check: &ServerCheck, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let mono = cx.theme().fonts.mono.clone();
        let name = self.server_name(cx);
        let (title, body, keys, accept) = match &check.trust {
            HostTrust::Changed {
                kind,
                before,
                fingerprint,
            } => (
                say_with("machines.server.keyChanged", &[("name", &name)]),
                say("machines.server.keyChangedHint"),
                vec![
                    say_with("machines.server.keyBefore", &[("before", &before)]),
                    say_with(
                        "machines.server.keyNow",
                        &[("kind", &kind_label(kind)), ("fingerprint", &fingerprint)],
                    ),
                ],
                say("machines.server.trustNew"),
            ),
            HostTrust::Unknown { kind, fingerprint } => (
                say_with("machines.server.keyAsk", &[("host", &check.host)]),
                say("machines.server.keyAskHint"),
                vec![format!("{} · {fingerprint}", kind_label(kind))],
                say("machines.server.trust"),
            ),
            HostTrust::Known => return div().into_any_element(),
        };
        let changed = matches!(check.trust, HostTrust::Changed { .. });
        div()
            .debug_selector(|| "server-confirm-key".into())
            .mt(px(6.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(if changed {
                StateTone::Failed.text(cx.theme()).opacity(0.5)
            } else {
                colors.border
            })
            .bg(colors.muted.opacity(0.2))
            .p(px(14.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .child(Icon::new(if changed { "shield-alert" } else { "shield" }).size(15.0))
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .line_height(px(18.0))
                    .text_color(colors.muted_foreground)
                    .child(body),
            )
            .children(keys.into_iter().map(|key| {
                div()
                    .font_family(mono.clone())
                    .text_size(px(11.0))
                    .child(key)
            }))
            .child(
                div()
                    .mt(px(4.0))
                    .flex()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        Button::new("server-key-cancel")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .text_size(12.0)
                            .on_click(cx.listener(|settings, _, _, cx| settings.retry_server(cx)))
                            .child(say("machines.common.cancel")),
                    )
                    .child(
                        Button::new("server-key-trust")
                            .variant(if changed {
                                ButtonVariant::Destructive
                            } else {
                                ButtonVariant::Default
                            })
                            .size(ButtonSize::Sm)
                            .text_size(12.0)
                            .on_click(cx.listener(|settings, _, _, cx| settings.trust_server(cx)))
                            .child(accept),
                    ),
            )
            .into_any_element()
    }

    /// Screen 3: the steps, in whatever state adding is.
    pub(super) fn server_steps(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let name = self.server_name(cx);
        let typed = self
            .connections
            .servers
            .address
            .read(cx)
            .text()
            .trim()
            .to_string();
        let adding = self.connections.servers.adding.clone();
        let mut body: Vec<AnyElement> = Vec::new();
        let head;
        let mut foot: Vec<AnyElement> = Vec::new();
        match adding {
            Some(Adding::Checking) | Some(Adding::Starting) => {
                head = self.steps_head(
                    say_with("machines.server.adding", &[("name", &name)]),
                    typed,
                    false,
                    cx,
                );
                body.push(self.step_row("connect", Mark::Running, None, None, cx));
            }
            Some(Adding::Confirm(check)) => {
                let address = format!("{}@{}", check.user, check.host);
                head = self.steps_head(
                    say_with("machines.server.adding", &[("name", &name)]),
                    address,
                    false,
                    cx,
                );
                body.push(self.step_row("connect", Mark::Running, None, None, cx));
                body.push(self.confirm_key(&check, cx));
            }
            Some(Adding::Job(job)) => {
                let state = job.outcome.state.as_str();
                let title = match state {
                    "ready" => say_with("machines.server.ready", &[("name", &job.name)]),
                    "installed" => say_with("machines.server.installed", &[("name", &job.name)]),
                    "failed" => say_with("machines.server.failed", &[("name", &job.name)]),
                    "stopped" => say_with("machines.server.stopped", &[("name", &job.name)]),
                    _ => say_with("machines.server.adding", &[("name", &job.name)]),
                };
                head = self.steps_head(title, job.address.clone(), job.running(), cx);
                for (step, mark, detail, seconds) in rows(&job) {
                    let detail = match (mark, &job.outcome.reason) {
                        (Mark::Failed, Some(reason)) if state == "failed" => Some(reason.clone()),
                        _ => detail,
                    };
                    body.push(self.step_row(&step, mark, detail, seconds, cx));
                }
                body.extend(job.outcome.problems.iter().map(|problem| {
                    div()
                        .ml(px(24.0))
                        .text_size(px(12.0))
                        .line_height(px(17.0))
                        .child(heard(&problem.what))
                        .child(
                            div()
                                .text_color(colors.muted_foreground)
                                .child(say_with("machines.server.fix", &[("fix", &problem.fix)])),
                        )
                        .into_any_element()
                }));
                if state == "failed" && job.outcome.changed == Some(false) {
                    body.push(
                        div()
                            .mt(px(6.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(12.0))
                            .text_color(StateTone::Done.text(cx.theme()))
                            .child(Icon::new("circle-check").size(14.0))
                            .child(say("machines.server.unchanged"))
                            .into_any_element(),
                    );
                }
                if state == "installed" {
                    body.push(
                        div()
                            .mt(px(6.0))
                            .text_size(px(12.0))
                            .line_height(px(18.0))
                            .text_color(colors.muted_foreground)
                            .child(say("machines.server.installedHint"))
                            .into_any_element(),
                    );
                }
                foot = self.steps_foot(&job, cx);
            }
            _ => return div().into_any_element(),
        }
        card(cx)
            .debug_selector(|| "server-steps".into())
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(head)
            .child(div().flex().flex_col().children(body))
            .when(!foot.is_empty(), |card| {
                card.child(div().flex().justify_end().gap(px(8.0)).children(foot))
            })
            .into_any_element()
    }

    fn steps_foot(&self, job: &ServerJob, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let button = |id: &'static str, text: String, variant: ButtonVariant| {
            Button::new(id)
                .variant(variant)
                .size(ButtonSize::Sm)
                .text_size(12.0)
                .child(text)
        };
        let close = button(
            "server-close",
            say("machines.common.close"),
            ButtonVariant::Ghost,
        )
        .on_click(cx.listener(|settings, _, _, cx| settings.close_server(cx)))
        .into_any_element();
        match job.outcome.state.as_str() {
            "ready" => vec![
                close,
                button(
                    "server-add-another",
                    say("machines.server.another"),
                    ButtonVariant::Outline,
                )
                .on_click(cx.listener(|settings, _, _, cx| settings.open_add_server(true, cx)))
                .into_any_element(),
            ],
            "installed" => vec![
                close,
                button(
                    "server-pair-again",
                    say("machines.server.pairAgain"),
                    ButtonVariant::Default,
                )
                .on_click(cx.listener(|settings, _, _, cx| settings.pair_server_again(cx)))
                .into_any_element(),
            ],
            "failed" | "stopped" => vec![
                button(
                    "server-copy",
                    say("machines.server.copy"),
                    ButtonVariant::Ghost,
                )
                .on_click(cx.listener(|settings, _, _, cx| settings.copy_server_details(cx)))
                .into_any_element(),
                close,
                button(
                    "server-retry",
                    say("machines.common.retry"),
                    ButtonVariant::Default,
                )
                .on_click(cx.listener(|settings, _, _, cx| settings.retry_server(cx)))
                .into_any_element(),
            ],
            _ => Vec::new(),
        }
    }
}

/// `ssh-ed25519` → `ED25519`, as the hosting panels show it.
fn kind_label(kind: &str) -> String {
    let kind = kind.strip_prefix("ssh-").unwrap_or(kind);
    if kind.starts_with("ecdsa") {
        "ECDSA".into()
    } else {
        kind.to_uppercase()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::servers::JobOutcome;

    #[test]
    fn a_running_job_shows_the_steps_still_to_come() {
        let job = ServerJob {
            steps: vec![JobStep {
                step: "probe".into(),
                state: "done".into(),
                detail: Some("Ubuntu".into()),
                seconds: Some(2),
            }],
            outcome: JobOutcome {
                state: "running".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let shown: Vec<_> = rows(&job)
            .into_iter()
            .map(|(step, mark, ..)| (step, mark == Mark::Waiting))
            .collect();
        assert_eq!(shown[0], ("connect".to_string(), false));
        assert_eq!(shown[1], ("probe".to_string(), false));
        assert_eq!(shown.len(), 6);
        assert!(shown[2..].iter().all(|(_, waiting)| *waiting));
        assert_eq!(kind_label("ssh-ed25519"), "ED25519");
        assert_eq!(kind_label("ecdsa-sha2-nistp256"), "ECDSA");
    }
}
