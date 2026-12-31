//! Testes › Conta de teste: what DCC signs in with, kept on this computer,
//! and its form. The secrets typed here are never read back.

use dcc_core::domain::project_testing::TESTING_FILE;
use dcc_infra::test_accounts::{AccountSummary, is_local_site, site_origin};
use gpui::{
    AnyElement, AppContext, Context, Entity, SharedString, Subscription, Window, div, prelude::*,
    px,
};

use super::Skills;
use super::detail::{column, hint, labelled, path, title};
use super::testing::{Kind, TestingForm, account_key};
use crate::data::desktop_api::DesktopApi;
use crate::data::project_testing::lines;
use crate::data::task_place::TaskPlace;
use crate::data::test_accounts::WrittenAccount;
use crate::data::test_copies::CopyKind;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::text_input::{TextInput, TextInputEvent};
use crate::ui::{Button, ButtonSize, Icon, Switch, Toaster};

const DOTS: &str = "••••••••••••";

/// The form's own fields; the name and the addresses are `TestingForm`'s.
pub(super) struct AccountFields {
    pub login: Entity<TextInput>,
    pub password: Entity<TextInput>,
    pub totp: Entity<TextInput>,
    /// What is kept now.
    kept: AccountSummary,
    forget_totp: bool,
    _events: Vec<Subscription>,
}

/// An origin as a person reads it: `localhost:3000`.
fn site_label(origin: &str) -> String {
    let short = if is_local_site(origin) {
        origin.strip_prefix("http://")
    } else {
        origin.strip_prefix("https://")
    };
    short.unwrap_or(origin).to_string()
}

fn kept_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "skills.testing.keptMac"
    } else {
        "skills.testing.keptHere"
    }
}

impl Skills {
    /// Accounts are written where the person is: a machine's task uses the
    /// copy that was sent to it (`copies.rs`).
    pub(super) fn keeps_accounts(&self) -> bool {
        self.can_write()
            && self
                .root
                .as_deref()
                .is_some_and(|root| TaskPlace::machine_of(root).is_none())
    }

    pub(super) fn account(&self, name: &str) -> Option<&AccountSummary> {
        self.accounts
            .iter()
            .find(|account| account.kept && account.name == name)
    }

    /// The account as this Mac keeps it, whichever computer the task is on.
    pub(super) fn kept_account(&self, name: &str) -> Option<&AccountSummary> {
        let sent = &self.copies.read.accounts;
        self.account(name)
            .or_else(|| sent.iter().find(|one| one.kept && one.name == name))
    }

    /// Asks this computer what it keeps of the accounts in the file.
    pub(super) fn read_accounts(&mut self, cx: &mut Context<Self>) {
        let names = self.testing.testing.accounts.clone();
        self.accounts.clear();
        let Some(task) = self.task.clone().filter(|_| self.keeps_accounts()) else {
            return;
        };
        let Some(api) = self.api.clone().filter(|_| !names.is_empty()) else {
            return;
        };
        self._accounts = Some(cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { api.test_accounts(&task, &names) })
                .await;
            let _ = this.update(cx, |skills, cx| {
                skills.accounts = read.unwrap_or_default();
                cx.notify();
            });
        }));
    }

    pub(super) fn account_line(&self, name: &str, cx: &gpui::App) -> SharedString {
        let signs_in = self.keeps_accounts()
            || self.copy_here(CopyKind::Account, name) != crate::data::test_copies::Copy::None;
        cx.t(match self.kept_account(name).filter(|_| signs_in) {
            Some(account) if account.has_totp => "skills.testing.accountAloneTotp",
            Some(_) => "skills.testing.accountAlone",
            None => "skills.testing.accountLine",
        })
    }

    pub(super) fn account_fields(
        &self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AccountFields {
        let kept = self.account(name).cloned().unwrap_or_default();
        let secret = |kept: bool, window: &mut Window, cx: &mut Context<Self>| {
            let hint = if kept {
                Translate::t(&**cx, "skills.testing.keepsSecret")
            } else {
                "".into()
            };
            cx.new(|cx| TextInput::new(window, cx).with_placeholder(hint).masked())
        };
        let password = secret(kept.kept, window, cx);
        let totp = secret(kept.has_totp, window, cx);
        let login = cx.new(|cx| {
            let mut input = TextInput::new(window, cx).with_placeholder("teste@loja.com");
            input.set_text(kept.login.clone(), cx);
            input
        });
        let events = [&login, &password, &totp]
            .into_iter()
            .map(|field| {
                cx.subscribe(field, |skills, _, event: &TextInputEvent, cx| match event {
                    TextInputEvent::Submitted => skills.save_testing(cx),
                    TextInputEvent::Cancelled => skills.close_testing(cx),
                    _ => cx.notify(),
                })
            })
            .collect();
        AccountFields {
            login,
            password,
            totp,
            kept,
            forget_totp: false,
            _events: events,
        }
    }

    /// The addresses a new account starts with: the project's own.
    pub(super) fn account_sites(&self, name: &str) -> String {
        if let Some(account) = self.account(name) {
            let sites: Vec<String> = account.sites.iter().map(|site| site_label(site)).collect();
            return sites.join("\n");
        }
        use dcc_core::domain::project_testing::TestAddress;
        let mut sites: Vec<String> = Vec::new();
        for environment in &self.testing.testing.environments {
            let site = match &environment.address {
                TestAddress::Local { port, .. } => format!("localhost:{port}"),
                // A live site is only looked at.
                TestAddress::Url { url } if !environment.production => match site_origin(url) {
                    Ok(origin) => site_label(&origin),
                    Err(_) => continue,
                },
                _ => continue,
            };
            if !sites.contains(&site) {
                sites.push(site);
            }
        }
        sites.join("\n")
    }

    /// The form as it goes, or what is missing in it.
    fn written_account(
        &self,
        form: &TestingForm,
        cx: &gpui::App,
    ) -> Result<WrittenAccount, &'static str> {
        let fields = form.account.as_ref().ok_or("skills.testing.saveError")?;
        let text = |input: &Entity<TextInput>| input.read(cx).text().to_string();
        let account = WrittenAccount {
            previous: form.previous.clone(),
            name: text(&form.name).trim().to_string(),
            login: text(&fields.login).trim().to_string(),
            password: text(&fields.password),
            totp: text(&fields.totp).trim().to_string(),
            forget_totp: fields.forget_totp,
            sites: lines(&form.list.read(cx).text()),
        };
        if account.name.is_empty() {
            return Err("skills.testing.nameRequired");
        }
        if account.login.is_empty() {
            return Err("skills.testing.loginRequired");
        }
        if account.password.is_empty() && !fields.kept.kept {
            return Err("skills.testing.passwordRequired");
        }
        if !account.totp.is_empty()
            && !account.forget_totp
            && dcc_infra::totp::TotpKey::parse(&account.totp).is_err()
        {
            return Err("skills.testing.totpInvalid");
        }
        if account.sites.is_empty() && self.tests_deploys().is_none() {
            return Err("skills.testing.sitesRequired");
        }
        if account.sites.iter().any(|site| site_origin(site).is_err()) {
            return Err("skills.testing.sitesInvalid");
        }
        Ok(account)
    }

    pub(super) fn save_account(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.testing_form.as_ref() else {
            return;
        };
        let account = match self.written_account(form, cx) {
            Ok(account) => account,
            Err(problem) => {
                Toaster::error(Translate::t(&**cx, problem), cx);
                return;
            }
        };
        let done = self.said("skills.testing.saved", account.name.clone(), cx);
        let picked = Some(account_key(&account.name));
        self.testing_write(
            move |api: &DesktopApi, root, task| api.save_test_account(root, task, &account),
            picked,
            done,
            cx,
        );
    }

    pub(super) fn delete_account(&mut self, name: String, cx: &mut Context<Self>) {
        let done = self.said("skills.testing.deleted", name.clone(), cx);
        // On a machine there is only the name, in the file.
        if !self.keeps_accounts() {
            let change = dcc_core::domain::project_testing::TestingChange::DeleteAccount { name };
            self.testing_change(change, None, done, cx);
            return;
        }
        self.testing_write(
            move |api: &DesktopApi, root, task| api.delete_test_account(root, task, &name),
            None,
            done,
            cx,
        );
    }

    fn warning(&self, cx: &Context<Self>) -> AnyElement {
        let colors = &cx.theme().colors;
        div()
            .flex()
            .gap(px(9.0))
            .px(px(12.0))
            .py(px(10.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(crate::ui::surface_edge(cx.theme()))
            .bg(colors.muted.opacity(0.5))
            .text_size(px(12.0))
            .line_height(px(18.0))
            .child(
                div()
                    .flex_none()
                    .mt(px(2.0))
                    .child(Icon::new("triangle-alert").size(14.0).color(colors.muted_foreground)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(cx.t("skills.testing.accountWarning")),
            )
            .into_any_element()
    }

    pub(super) fn account_form(
        &self,
        form: &TestingForm,
        parts: &mut Vec<AnyElement>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(fields) = &form.account else {
            return;
        };
        parts.insert(1, self.warning(cx));
        parts.push(self.rule_field(
            cx.t("skills.testing.login"),
            &fields.login,
            false,
            window,
            cx,
        ));
        parts.push(self.rule_field(
            cx.t("skills.testing.password"),
            &fields.password,
            false,
            window,
            cx,
        ));
        let mut totp = div().child(self.rule_field(
            cx.t("skills.testing.totp"),
            &fields.totp,
            false,
            window,
            cx,
        ));
        totp = totp.child(self.testing_note("skills.testing.totpHint", cx));
        if fields.kept.has_totp {
            let this = cx.entity().downgrade();
            totp = totp.child(
                div()
                    .mt(px(10.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .text_size(px(12.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(cx.t("skills.testing.totpForget")),
                    )
                    .child(
                        Switch::new("testing-forget-totp", fields.forget_totp).on_toggle(
                            move |on, _, cx| {
                                let _ = this.update(cx, |skills, cx| {
                                    skills.change_form(
                                        |form| {
                                            if let Some(fields) = &mut form.account {
                                                fields.forget_totp = on;
                                            }
                                        },
                                        cx,
                                    )
                                });
                            },
                        ),
                    ),
            );
        }
        parts.push(totp.into_any_element());
        parts.push(self.testing_list_field(
            form,
            "skills.testing.sites",
            if self.tests_deploys().is_some() {
                "skills.testing.sitesDeployHint"
            } else {
                "skills.testing.sitesHint"
            },
            window,
            cx,
        ));
        parts.push(hint(cx.t(kept_key()), cx));
    }

    pub(super) fn account_detail(&self, name: &str, cx: &mut Context<Self>) -> AnyElement {
        let keeps = self.keeps_accounts();
        let kept = self.kept_account(name).cloned();
        let signs_in = keeps
            || self.copy_here(CopyKind::Account, name) != crate::data::test_copies::Copy::None;
        let mut parts = vec![title(
            name.to_string().into(),
            cx.t(if kept.is_some() && signs_in {
                "skills.testing.accountKeptText"
            } else {
                "skills.testing.accountText"
            }),
            cx,
        )];
        match &kept {
            Some(account) => {
                parts.push(labelled(
                    cx.t("skills.testing.login"),
                    account.login.clone(),
                    cx,
                ));
                parts.push(labelled(cx.t("skills.testing.password"), DOTS.into(), cx));
                let totp = if account.has_totp {
                    DOTS.to_string()
                } else {
                    cx.t("skills.testing.totpNone").to_string()
                };
                parts.push(labelled(cx.t("skills.testing.totpShort"), totp, cx));
                let mut sites: Vec<String> =
                    account.sites.iter().map(|site| site_label(site)).collect();
                if self.tests_deploys().is_some() {
                    sites.push(cx.t("skills.testing.sitesDeploys").to_string());
                }
                parts.push(labelled(cx.t("skills.testing.sites"), sites.join(", "), cx));
                parts.extend(self.copy_rows(CopyKind::Account, name, cx));
                parts.push(hint(cx.t(kept_key()), cx));
            }
            None if keeps => parts.push(hint(cx.t("skills.testing.accountHint"), cx)),
            None => parts.push(hint(cx.t("skills.testing.accountMachine"), cx)),
        }
        parts.push(path(TESTING_FILE.into(), cx));
        let (edit, gone, now) = (name.to_string(), name.to_string(), name.to_string());
        let blocked = self.blocked();
        let first = if kept.is_some() && signs_in {
            Some(
                Button::new("testing-sign-in")
                    .size(ButtonSize::Sm)
                    .disabled(blocked)
                    .on_click(
                        cx.listener(move |skills, _, _, cx| skills.ask_for_sign_in(&now, cx)),
                    )
                    .child(Icon::new("play").size(13.0))
                    .child(cx.t("skills.testing.signInNow")),
            )
        } else {
            keeps.then(|| {
                Button::new("testing-keep-account")
                    .size(ButtonSize::Sm)
                    .disabled(blocked)
                    .on_click(cx.listener(move |skills, _, window, cx| {
                        skills.open_testing(Kind::Account, &now, window, cx)
                    }))
                    .child(Icon::new("key-round").size(13.0))
                    .child(cx.t("skills.testing.keepAccount"))
            })
        };
        let actions = if kept.is_some() && keeps {
            self.actions(
                ["testing-edit", "testing-delete"],
                move |skills, window, cx| skills.open_testing(Kind::Account, &edit, window, cx),
                move |skills, cx| skills.delete_testing(Kind::Account, &gone, cx),
                cx,
            )
        } else {
            Button::new("testing-delete")
                .variant(crate::ui::ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .disabled(blocked)
                .on_click(cx.listener(move |skills, _, _, cx| {
                    skills.delete_testing(Kind::Account, &gone, cx)
                }))
                .child(cx.t("skills.delete"))
                .into_any_element()
        };
        let foot = div()
            .flex()
            .flex_1()
            .items_center()
            .gap(px(8.0))
            .children(first)
            .child(actions)
            .into_any_element();
        self.side("testing-account", column(parts), Some(foot), cx)
    }

    /// Where to try the account: the project's environment it signs in to,
    /// else its first address. Said outright, for a task that was testing
    /// somewhere else.
    fn sign_in_place(&self, name: &str) -> String {
        let sites = self.kept_account(name).map_or(&[][..], |account| &account.sites);
        let environment = self
            .testing
            .testing
            .environments
            .iter()
            .filter(|environment| !environment.production)
            .find_map(|environment| {
                let origin = site_origin(&environment.url()?).ok()?;
                sites
                    .contains(&origin)
                    .then(|| format!("“{}” ({})", environment.name, site_label(&origin)))
            });
        environment
            .or_else(|| {
                let deploy = self.tests_deploys().filter(|_| sites.is_empty())?;
                Some(format!("“{}”", deploy.name))
            })
            .or_else(|| sites.first().map(|site| site_label(site)))
            .unwrap_or_default()
    }

    /// "Testar entrada".
    fn ask_for_sign_in(&mut self, name: &str, cx: &mut Context<Self>) {
        let args = Args::default()
            .with("name", name.to_string())
            .with("place", self.sign_in_place(name));
        let text = Translate::t_with(&**cx, "skills.testing.signInPrompt", &args);
        self.ask_agent(text.to_string(), cx);
    }
}
