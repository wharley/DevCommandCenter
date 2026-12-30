//! Testes › Ambiente: where the address comes from (this computer, the
//! commit's deploy, a fixed site, a command) and what the person decides of
//! a published one on this computer: its access header, and whether the
//! agent sends and pays there without asking.

use dcc_core::domain::project_testing::{TestAddress, TestEnvironment, TestingChange};
use dcc_infra::test_environments::{EnvironmentSummary, split_header};
use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, SharedString, Subscription, Window, div,
    prelude::*, px,
};

use super::Skills;
use super::testing::{Kind, TestingForm, environment_key};
use super::testing_form::label;
use crate::data::desktop_api::DesktopApi;
use crate::data::test_environments::WrittenEnvironment;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::text_input::{TextInput, TextInputEvent};
use crate::ui::{Switch, ToggleGroup};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Source {
    #[default]
    Local,
    Deploy,
    Fixed,
    Command,
}

const SOURCES: [Source; 4] = [Source::Local, Source::Deploy, Source::Fixed, Source::Command];

impl Source {
    pub fn of(address: &TestAddress) -> Self {
        match address {
            TestAddress::Local { .. } => Self::Local,
            TestAddress::Deploy { .. } => Self::Deploy,
            TestAddress::Url { .. } => Self::Fixed,
            TestAddress::Command { .. } => Self::Command,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "skills.testing.thisComputer",
            Self::Deploy => "skills.testing.deployAddress",
            Self::Fixed => "skills.testing.fixedAddress",
            Self::Command => "skills.testing.commandAddress",
        }
    }

    pub fn placeholder(self) -> &'static str {
        match self {
            Self::Local => "skills.testing.portPlaceholder",
            Self::Deploy => "skills.testing.deployPlaceholder",
            Self::Fixed => "skills.testing.urlPlaceholder",
            Self::Command => "skills.testing.commandPlaceholder",
        }
    }

    /// What a new one starts with.
    fn first(self) -> &'static str {
        match self {
            Self::Local => "3000",
            Self::Deploy => "Preview",
            _ => "",
        }
    }
}

/// The form's own fields; the address and the name are `TestingForm`'s.
pub(super) struct EnvironmentFields {
    pub header: Entity<TextInput>,
    kept: EnvironmentSummary,
    pub forget_header: bool,
    pub unasked: bool,
    _event: Subscription,
}

fn switch_row(
    id: &'static str,
    on: bool,
    text: SharedString,
    about: Option<SharedString>,
    toggle: impl Fn(bool, &mut Window, &mut gpui::App) + 'static,
    cx: &gpui::App,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(14.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .child(text),
                )
                .children(about.map(|about| {
                    div()
                        .mt(px(2.0))
                        .text_size(px(11.5))
                        .line_height(px(17.0))
                        .text_color(cx.theme().colors.muted_foreground)
                        .child(about)
                })),
        )
        .child(Switch::new(id, on).on_toggle(toggle))
        .into_any_element()
}

impl Skills {
    pub(super) fn environment_summary(&self, name: &str) -> Option<&EnvironmentSummary> {
        self.environments.iter().find(|one| one.name == name)
    }

    /// Asks this computer what the person decided of the published ones.
    pub(super) fn read_environments(&mut self, cx: &mut Context<Self>) {
        self.environments.clear();
        let published: Vec<TestEnvironment> = self
            .testing
            .testing
            .environments
            .iter()
            .filter(|one| !matches!(one.address, TestAddress::Local { .. }))
            .cloned()
            .collect();
        let Some(task) = self.task.clone().filter(|_| self.keeps_accounts()) else {
            return;
        };
        let Some(api) = self.api.clone().filter(|_| !published.is_empty()) else {
            return;
        };
        self._environments = Some(cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { api.test_environments(&task, &published) })
                .await;
            let _ = this.update(cx, |skills, cx| {
                skills.environments = read.unwrap_or_default();
                cx.notify();
            });
        }));
    }

    pub(super) fn environment_form(
        &self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> EnvironmentFields {
        let kept = self.environment_summary(name).cloned().unwrap_or_default();
        let hint = if kept.header.is_empty() {
            Translate::t(&**cx, "skills.testing.headerPlaceholder")
        } else {
            self.said("skills.testing.keepsHeader", kept.header.clone(), cx)
        };
        let header = cx.new(|cx| TextInput::new(window, cx).with_placeholder(hint).masked());
        let event = cx.subscribe(&header, |skills, _, event: &TextInputEvent, cx| match event {
            TextInputEvent::Submitted => skills.save_testing(cx),
            TextInputEvent::Cancelled => skills.close_testing(cx),
            _ => cx.notify(),
        });
        EnvironmentFields {
            header,
            unasked: kept.unasked,
            kept,
            forget_header: false,
            _event: event,
        }
    }

    /// Another source: the field asks for something else.
    pub(super) fn set_source(&mut self, source: Source, cx: &mut Context<Self>) {
        let hint = Translate::t(&**cx, source.placeholder());
        let Some(form) = self.testing_form.as_mut().filter(|form| form.source != source) else {
            return;
        };
        form.source = source;
        // What was allowed was for the address before.
        if let Some(fields) = &mut form.published {
            fields.unasked = false;
        }
        form.address.update(cx, |input, cx| {
            input.set_placeholder(hint, cx);
            input.set_text(source.first(), cx);
        });
        cx.notify();
    }

    pub(super) fn written_address(
        &self,
        form: &TestingForm,
        cx: &gpui::App,
    ) -> Result<TestAddress, &'static str> {
        let text = |input: &Entity<TextInput>| input.read(cx).text().trim().to_string();
        let address = text(&form.address);
        Ok(match form.source {
            Source::Local => TestAddress::Local {
                command: text(&form.start),
                port: address
                    .parse()
                    .ok()
                    .filter(|port| *port > 0)
                    .ok_or("skills.testing.portInvalid")?,
            },
            Source::Deploy if address.is_empty() => {
                return Err("skills.testing.deployRequired");
            }
            Source::Deploy => TestAddress::Deploy {
                environment: address,
            },
            Source::Command if address.is_empty() => {
                return Err("skills.testing.commandRequired");
            }
            Source::Command => TestAddress::Command { command: address },
            Source::Fixed => {
                let url = if address.contains("://") {
                    address
                } else {
                    format!("https://{address}")
                };
                dcc_core::domain::browser::validate_browser_url(&url)
                    .map_err(|_| "skills.testing.urlInvalid")?;
                TestAddress::Url { url }
            }
        })
    }

    /// What this computer keeps of a published one; none where it goes in
    /// the file alone. A header that is none says so.
    pub(super) fn written_environment(
        &self,
        form: &TestingForm,
        cx: &gpui::App,
    ) -> Result<Option<WrittenEnvironment>, &'static str> {
        let kept = self.environment_summary(&form.previous);
        let Some(fields) = form
            .published
            .as_ref()
            .filter(|_| self.keeps_accounts())
            .filter(|_| form.source != Source::Local || kept.is_some())
        else {
            return Ok(None);
        };
        if form.source == Source::Local || form.production {
            return Ok(Some(WrittenEnvironment {
                forget_header: true,
                ..Default::default()
            }));
        }
        let header = fields.header.read(cx).text().trim().to_string();
        if !header.is_empty() && !fields.forget_header && split_header(&header).is_none() {
            return Err("skills.testing.headerInvalid");
        }
        Ok(Some(WrittenEnvironment {
            header: if fields.forget_header { String::new() } else { header },
            forget_header: fields.forget_header,
            unasked: fields.unasked,
        }))
    }

    pub(super) fn save_published(
        &mut self,
        previous: String,
        environment: TestEnvironment,
        kept: WrittenEnvironment,
        done: SharedString,
        cx: &mut Context<Self>,
    ) {
        let picked = Some(environment_key(&environment.name));
        self.testing_write(
            move |api: &DesktopApi, root, task| {
                api.save_test_environment(root, task, &previous, &environment, &kept)
            },
            picked,
            done,
            cx,
        );
    }

    pub(super) fn delete_environment(&mut self, name: String, cx: &mut Context<Self>) {
        let done = self.said("skills.testing.deleted", name.clone(), cx);
        if self.environment_summary(&name).is_none() {
            self.testing_change(TestingChange::DeleteEnvironment { name }, None, done, cx);
            return;
        }
        self.testing_write(
            move |api: &DesktopApi, root, task| api.delete_test_environment(root, task, &name),
            None,
            done,
            cx,
        );
    }

    pub(super) fn environment_fields(
        &self,
        form: &TestingForm,
        parts: &mut Vec<AnyElement>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity().downgrade();
        let at = SOURCES.iter().position(|source| *source == form.source);
        parts.push(
            div()
                .child(label(cx.t("skills.testing.addressFrom")))
                .child(
                    ToggleGroup::new(
                        "testing-kind",
                        SOURCES.iter().map(|source| cx.t(source.label())).collect(),
                        at,
                    )
                    .on_select(move |index, _, cx| {
                        let _ = this.update(cx, |skills, cx| skills.set_source(SOURCES[index], cx));
                    }),
                )
                .into_any_element(),
        );
        if form.source == Source::Local {
            parts.push(
                div()
                    .child(
                        div()
                            .flex()
                            .gap(px(14.0))
                            .child(self.rule_field(
                                cx.t("skills.testing.port"),
                                &form.address,
                                true,
                                window,
                                cx,
                            ))
                            .child(self.rule_field(
                                cx.t("skills.testing.startOptional"),
                                &form.start,
                                true,
                                window,
                                cx,
                            )),
                    )
                    .child(self.testing_note("skills.testing.localHint", cx))
                    .into_any_element(),
            );
            return;
        }
        let (name, note) = match form.source {
            Source::Deploy => ("skills.testing.deployName", Some("skills.testing.deployHint")),
            Source::Command => ("skills.testing.commandName", Some("skills.testing.commandHint")),
            _ => ("skills.testing.address", None),
        };
        parts.push(
            div()
                .child(self.rule_field(cx.t(name), &form.address, true, window, cx))
                .children(note.map(|note| self.testing_note(note, cx)))
                .into_any_element(),
        );
        let this = cx.entity().downgrade();
        let test = switch_row(
            "testing-is-test",
            !form.production,
            cx.t("skills.testing.isTest"),
            Some(cx.t("skills.testing.isTestHint")),
            move |on, _, cx| {
                let _ = this.update(cx, |skills, cx| {
                    skills.change_form(
                        |form| {
                            form.production = !on;
                            if let Some(fields) = form.published.as_mut().filter(|_| !on) {
                                fields.unasked = false;
                            }
                        },
                        cx,
                    )
                });
            },
            cx,
        );
        // A live site is only looked at, and a machine keeps nothing yet.
        let Some(fields) = form
            .published
            .as_ref()
            .filter(|_| !form.production && self.keeps_accounts())
        else {
            parts.push(test);
            return;
        };
        let mut header = div()
            .child(self.rule_field(
                cx.t("skills.testing.header"),
                &fields.header,
                false,
                window,
                cx,
            ))
            .child(self.testing_note("skills.testing.headerHint", cx));
        if !fields.kept.header.is_empty() {
            let this = cx.entity().downgrade();
            header = header.child(div().mt(px(10.0)).child(switch_row(
                "testing-forget-header",
                fields.forget_header,
                cx.t("skills.testing.headerForget"),
                None,
                move |on, _, cx| {
                    let _ = this.update(cx, |skills, cx| {
                        skills.change_form(
                            |form| {
                                if let Some(fields) = &mut form.published {
                                    fields.forget_header = on;
                                }
                            },
                            cx,
                        )
                    });
                },
                cx,
            )));
        }
        parts.push(header.into_any_element());
        parts.push(test);
        let this = cx.entity().downgrade();
        parts.push(switch_row(
            "testing-unasked",
            fields.unasked,
            cx.t("skills.testing.unasked"),
            Some(cx.t("skills.testing.unaskedHint")),
            move |on, _, cx| {
                let _ = this.update(cx, |skills, cx| {
                    skills.change_form(
                        |form| {
                            if let Some(fields) = &mut form.published {
                                fields.unasked = on;
                            }
                        },
                        cx,
                    )
                });
            },
            cx,
        ));
    }

    /// Whether a test account of this project may sign in on its deploys.
    pub(super) fn tests_deploys(&self) -> Option<&TestEnvironment> {
        self.testing.testing.environments.iter().find(|one| {
            !one.production && matches!(one.address, TestAddress::Deploy { .. })
        })
    }

    /// `Kind::Environment`'s delete goes here, the others' to the file.
    pub(super) fn deletes_apart(&mut self, kind: Kind, name: &str, cx: &mut Context<Self>) -> bool {
        match kind {
            Kind::Account => self.delete_account(name.to_string(), cx),
            Kind::Environment => self.delete_environment(name.to_string(), cx),
            _ => return false,
        }
        true
    }

    pub(super) fn header_line(&self, name: &str) -> Option<String> {
        let header = &self.environment_summary(name)?.header;
        (!header.is_empty()).then(|| format!("{header}: ••••••••"))
    }

    pub(super) fn unasked_line(&self, name: &str, cx: &gpui::App) -> Option<SharedString> {
        self.environment_summary(name)?
            .unasked
            .then(|| cx.t_with("skills.testing.unaskedOn", &Args::default()))
    }
}
