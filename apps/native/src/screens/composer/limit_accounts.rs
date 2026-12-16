//! "Ou continue em outra conta:" under the usage-limit strip: one button per
//! other account of the task's provider (the system login included), each
//! with how much of its plan is left; an account that is out of limit too
//! is off. A click moves the task to that account and sends the usual
//! continuation; the automatic resume never switches accounts.

use dcc_core::domain::provider::{ProviderAccount, ProviderAccountUsage};
use gpui::{AnyElement, Context, SharedString, Task, div, prelude::*, px};

use super::Composer;
use super::strips::StripAction;
use crate::data::desktop_api::DesktopApi;
use crate::data::provider_accounts::of_provider;
use crate::data::provider_usage::tightest;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonVariant, Icon, Tooltip, spinner};

/// How much of an account's plan is left, in its tightest window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Left {
    Percent(i64),
    Exhausted,
}

/// One account the task can continue on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Choice {
    /// `None` is the system login.
    pub id: Option<String>,
    /// `None` is "Padrão".
    pub label: Option<String>,
    pub left: Option<Left>,
}

#[derive(Default)]
pub(crate) struct LimitAccounts {
    /// The stopped session and its account the choices were read for.
    read_for: Option<(String, Option<String>)>,
    pub(crate) choices: Vec<Choice>,
    /// The account a click is moving the task to.
    pending: Option<Option<String>>,
    _read: Option<Task<()>>,
}

/// The provider's accounts other than `current`, the system login first.
pub(crate) fn choices(
    accounts: &[ProviderAccount],
    provider_id: &str,
    current: Option<&str>,
) -> Vec<Choice> {
    let mine = of_provider(accounts, provider_id);
    if mine.is_empty() {
        return Vec::new();
    }
    std::iter::once(Choice {
        id: None,
        label: None,
        left: None,
    })
    .chain(mine.into_iter().map(|account| Choice {
        id: Some(account.id.clone()),
        label: Some(account.label.clone()),
        left: None,
    }))
    .filter(|choice| choice.id.as_deref() != current)
    .collect()
}

/// `mostConstrainedUsageWindow`, as the button says it.
pub(crate) fn left_of(usage: Option<&ProviderAccountUsage>) -> Option<Left> {
    tightest(usage).map(|window| {
        if window.is_exhausted {
            Left::Exhausted
        } else {
            Left::Percent(window.remaining_percent.round() as i64)
        }
    })
}

impl Composer {
    /// Reads the choices once per stopped session and account.
    pub(crate) fn sync_limit_accounts(&mut self, cx: &mut Context<Self>) {
        let wanted = self
            .session
            .usage_limit
            .as_ref()
            .and(self.session.session_id.clone())
            .map(|session| (session, self.session.account_id.clone()));
        if wanted == self.limit_accounts.read_for {
            return;
        }
        self.limit_accounts = LimitAccounts {
            read_for: wanted.clone(),
            ..Default::default()
        };
        let Some(provider) = wanted
            .as_ref()
            .and(self.session.provider_id.as_deref())
            .and_then(|id| {
                self.catalog
                    .as_ref()?
                    .iter()
                    .find(|provider| provider.id.0 == id)
            })
            .filter(|provider| provider.capabilities.supports_accounts)
            .cloned()
        else {
            return;
        };
        // Tests set the choices themselves; a read would reach the desktop.
        // A machine's accounts are its own, not this computer's.
        if cfg!(test) || self.machine().is_some() {
            return;
        }
        let Some(api) = self.endpoint.clone().or_else(DesktopApi::load) else {
            return;
        };
        let current = self.session.account_id.clone();
        let base = crate::data::provider_runtime::load().runtime_for(&provider);
        let reads_usage = provider.capabilities.supports_account_usage;
        self.limit_accounts._read = Some(cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move {
                    let accounts = api.provider_accounts().ok()?;
                    let mut found = choices(&accounts, &provider.id.0, current.as_deref());
                    if reads_usage {
                        for choice in &mut found {
                            let mut runtime = base.clone();
                            runtime.account_id = choice.id.clone();
                            let usage = api
                                .provider_usage(&provider.id.0, Some(&runtime))
                                .ok()
                                .flatten();
                            choice.left = left_of(usage.as_ref());
                        }
                    }
                    Some(found)
                })
                .await;
            let _ = this.update(cx, |composer, cx| {
                if composer.limit_accounts.read_for == wanted {
                    composer.limit_accounts.choices = read.unwrap_or_default();
                    cx.notify();
                }
            });
        }));
    }

    /// "Continuar com <conta>".
    pub(crate) fn resume_on_account(&mut self, account: Option<String>, cx: &mut Context<Self>) {
        let Some(session) = self.session.session_id.clone() else {
            return;
        };
        self.limit_accounts.pending = Some(account.clone());
        self.run_strip(
            StripAction::ResumeOnAccount,
            move |api| api.resume_after_usage_limit_on_account(&session, account.as_deref()),
            |message, cx| {
                cx.t_with(
                    "usageLimit.resumeFailed",
                    &Args::default().with("message", message.to_string()),
                )
            },
            cx,
        );
    }
}

/// The row under the strip, or nothing without another account.
pub(super) fn other_accounts(
    composer: &Composer,
    disabled: bool,
    cx: &mut Context<Composer>,
) -> Option<AnyElement> {
    let state = &composer.limit_accounts;
    if state.choices.is_empty() {
        return None;
    }
    let colors = cx.theme().colors.clone();
    let moving = composer.strip_busy == Some(StripAction::ResumeOnAccount);
    let buttons = state.choices.iter().map(|choice| {
        let key = choice.id.clone().unwrap_or_else(|| "default".to_string());
        let id = format!("usage-limit-account-{key}");
        let name = choice
            .label
            .clone()
            .unwrap_or_else(|| cx.t("usageLimit.defaultAccount").to_string());
        let left = choice.left.map(|left| match left {
            Left::Exhausted => cx.t("usageLimit.accountExhausted"),
            Left::Percent(percent) => cx.t_with(
                "usageLimit.accountLeft",
                &Args::default().with("percent", percent.to_string()),
            ),
        });
        let busy = moving && state.pending.as_ref() == Some(&choice.id);
        let account = choice.id.clone();
        let button = Button::new(SharedString::from(id.clone()))
            .variant(ButtonVariant::Outline)
            .disabled(disabled || choice.left == Some(Left::Exhausted))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .text_size(px(11.0))
                    .child(if busy {
                        spinner(SharedString::from(format!("{id}-busy")), 12.0).into_any_element()
                    } else {
                        Icon::new("arrow-left-right").size(12.0).into_any_element()
                    })
                    .child(cx.t_with("usageLimit.continueOn", &Args::default().with("name", name)))
                    .children(left.map(|left| {
                        div()
                            .text_color(colors.muted_foreground)
                            .child(format!("· {left}"))
                    })),
            )
            .on_click(cx.listener(move |composer, _, _, cx| {
                composer.resume_on_account(account.clone(), cx)
            }));
        Tooltip::text(
            SharedString::from(format!("{id}-tip")),
            button,
            cx.t("usageLimit.continueOnHint"),
        )
    });
    Some(
        div()
            .mt(px(8.0))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(colors.muted_foreground)
                    .child(cx.t("usageLimit.otherAccounts")),
            )
            .children(buttons)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use dcc_core::domain::provider::{ProviderAccountUsageState, ProviderId, ProviderUsageWindow};

    use super::*;

    fn account(id: &str, provider: &str, created_at: &str) -> ProviderAccount {
        ProviderAccount {
            id: id.to_string(),
            provider_id: ProviderId(provider.to_string()),
            label: id.to_uppercase(),
            config_dir: format!("/accounts/{id}"),
            managed: true,
            created_at: created_at.to_string(),
        }
    }

    #[test]
    fn the_current_account_is_left_out_and_the_system_login_comes_first() {
        let accounts = [
            account("zedy", "claude_code", "2026-10-14T10:00:00Z"),
            account("work", "codex", "2026-10-14T09:00:00Z"),
            account("home", "claude_code", "2026-10-13T10:00:00Z"),
        ];
        let ids = |current| -> Vec<Option<String>> {
            choices(&accounts, "claude_code", current)
                .into_iter()
                .map(|choice| choice.id)
                .collect()
        };
        assert_eq!(
            ids(Some("zedy")),
            vec![None, Some("home".to_string())],
            "oldest first, another provider's account never offered",
        );
        assert_eq!(
            ids(None),
            vec![Some("home".to_string()), Some("zedy".to_string())],
            "on the system login, only the named accounts",
        );
        assert!(
            choices(&accounts, "gemini", None).is_empty(),
            "a provider without accounts offers nothing",
        );
    }

    #[test]
    fn the_tightest_window_says_what_is_left() {
        let window = |id: &str, remaining: f64, exhausted: bool| ProviderUsageWindow {
            id: id.to_string(),
            used_percent: 100.0 - remaining,
            remaining_percent: remaining,
            resets_at: None,
            window_duration_minutes: None,
            is_exhausted: exhausted,
        };
        let usage = |windows| ProviderAccountUsage {
            provider_id: ProviderId("claude_code".to_string()),
            state: ProviderAccountUsageState::Available,
            windows,
            reset_credits: None,
            plan_type: None,
            extras: Vec::new(),
            updated_at: String::new(),
            is_cached: false,
        };
        let some = usage(vec![window("5h", 62.4, false), window("7d", 37.6, false)]);
        assert_eq!(left_of(Some(&some)), Some(Left::Percent(38)));
        let out = usage(vec![window("5h", 80.0, false), window("7d", 0.0, true)]);
        assert_eq!(left_of(Some(&out)), Some(Left::Exhausted));
        assert_eq!(left_of(None), None);
    }
}
