//! "Testes": how the project is tested, next to its rules — where it opens,
//! the flows a person walks through and what is never done. The forms'
//! fields and the writes, each one change to the file as it is there.

use dcc_core::domain::project_rules::split_list;
use dcc_core::domain::project_testing::{
    ProjectTesting, TestAddress, TestEnvironment, TestFlow, TestingChange,
};
use gpui::{AppContext, Context, Entity, SharedString, Subscription, Window};

use super::{Section, Skills, SkillsEvent};
use crate::data::desktop_api::{ApiError, DesktopApi};
use crate::data::project_rules::joined;
use crate::data::project_testing::{draft_prompt, lines};
use crate::data::task_place::TaskPlace;
use crate::i18n::{Args, Translate};
use crate::ui::Toaster;
use crate::ui::text_area::{TextArea, TextAreaEvent};
use crate::ui::text_input::{TextInput, TextInputEvent};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Environment,
    Flow,
    Never,
    Account,
}

/// What is being written; `previous` is its name before, empty for a new one.
pub(super) struct TestingForm {
    pub kind: Kind,
    pub previous: String,
    pub name: Entity<TextInput>,
    /// An environment's port, or its site.
    pub address: Entity<TextInput>,
    pub start: Entity<TextInput>,
    pub local: bool,
    pub production: bool,
    /// A flow's environment; empty: any.
    pub environment: String,
    pub when_changed: Entity<TextInput>,
    /// A flow's steps or the limits, one per line.
    pub list: Entity<TextArea>,
    /// An account's own fields (`account.rs`); its addresses are the list.
    pub account: Option<super::account::AccountFields>,
    _events: Vec<Subscription>,
}

impl TestingForm {
    pub fn is_new(&self) -> bool {
        self.previous.is_empty() && self.kind != Kind::Never
    }
}

/// The keys of the list's rows.
pub(super) const DRAFT: &str = "draft";
pub(super) const NEVER: &str = "never";
pub(super) fn environment_key(name: &str) -> String {
    format!("environment:{name}")
}
pub(super) fn account_key(name: &str) -> String {
    format!("account:{name}")
}
pub(super) fn flow_key(name: &str) -> String {
    format!("flow:{name}")
}

impl Skills {
    pub(super) fn testing_is_blank(&self) -> bool {
        !self.loading && self.testing.testing.is_empty() && self.testing.draft.is_none()
    }

    /// The first part of the project a new form is about.
    pub(super) fn open_new_test(
        &mut self,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_testing(kind, "", window, cx);
    }

    /// The form of an item of the file, or an empty one.
    pub(super) fn open_testing(
        &mut self,
        kind: Kind,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let testing: &ProjectTesting = &self.testing.testing;
        let environment = testing.environment(name).cloned().unwrap_or_default();
        let flow = testing.flow(name).cloned().unwrap_or_else(|| TestFlow {
            environment: testing
                .environments
                .first()
                .map(|environment| environment.name.clone())
                .unwrap_or_default(),
            ..Default::default()
        });
        let list = match kind {
            Kind::Flow => flow.steps.join("\n"),
            Kind::Never => testing.never.join("\n"),
            Kind::Environment => String::new(),
            Kind::Account => self.account_sites(name),
        };
        let account =
            (kind == Kind::Account).then(|| self.account_fields(name, window, cx));
        let (local, address, start) = match &environment.address {
            TestAddress::Local { command, port } => (true, port.to_string(), command.clone()),
            TestAddress::Url { url } => (false, url.clone(), String::new()),
            _ => (false, String::new(), String::new()),
        };
        let key = match kind {
            Kind::Environment => "skills.testing.environmentPlaceholder",
            Kind::Flow | Kind::Never => "skills.testing.flowPlaceholder",
            Kind::Account => "skills.testing.accountPlaceholder",
        };
        let t = |key: &str, cx: &Context<Self>| Translate::t(&**cx, key);
        let input = |text: String,
                     hint: SharedString,
                     window: &mut Window,
                     cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut input = TextInput::new(window, cx).with_placeholder(hint);
                input.set_text(text, cx);
                input
            })
        };
        let name_field = input(name.to_string(), t(key, cx), window, cx);
        let address = input(
            address,
            t(
                if local {
                    "skills.testing.portPlaceholder"
                } else {
                    "skills.testing.urlPlaceholder"
                },
                cx,
            ),
            window,
            cx,
        );
        let start = input(start, t("skills.testing.startPlaceholder", cx), window, cx);
        let when_changed = input(
            joined(&flow.when_changed),
            t("skills.rules.pathsPlaceholder", cx),
            window,
            cx,
        );
        let hint = t(
            match kind {
                Kind::Never => "skills.testing.neverPlaceholder",
                Kind::Account => "skills.testing.sitesPlaceholder",
                _ => "skills.testing.stepsPlaceholder",
            },
            cx,
        );
        let area = cx.new(|cx| {
            let mut area = TextArea::new(window, cx)
                .with_placeholder(hint)
                .with_min_height(if kind == Kind::Account { 62.0 } else { 142.0 });
            area.set_text(&list, cx);
            area
        });
        let mut events: Vec<Subscription> = [&name_field, &address, &start, &when_changed]
            .into_iter()
            .map(|field| {
                cx.subscribe(field, |skills, _, event: &TextInputEvent, cx| match event {
                    TextInputEvent::Submitted => skills.save_testing(cx),
                    TextInputEvent::Cancelled => skills.close_testing(cx),
                    _ => cx.notify(),
                })
            })
            .collect();
        events.push(
            cx.subscribe(&area, |skills, area, event: &TextAreaEvent, cx| match event {
                TextAreaEvent::Submitted => area.update(cx, |area, cx| area.insert("\n", cx)),
                TextAreaEvent::Cancelled => skills.close_testing(cx),
                _ => {}
            }),
        );
        let focus = if kind == Kind::Never {
            gpui::Focusable::focus_handle(area.read(cx), cx)
        } else {
            gpui::Focusable::focus_handle(name_field.read(cx), cx)
        };
        window.focus(&focus, cx);
        self.section = Section::Testing;
        self.testing_form = Some(TestingForm {
            kind,
            previous: name.to_string(),
            name: name_field,
            address,
            start,
            local,
            production: environment.production,
            environment: flow.environment,
            when_changed,
            list: area,
            account,
            _events: events,
        });
        cx.notify();
    }

    pub(super) fn close_testing(&mut self, cx: &mut Context<Self>) {
        if !self.busy {
            self.testing_form = None;
            cx.notify();
        }
    }

    pub(super) fn change_form(
        &mut self,
        change: impl FnOnce(&mut TestingForm),
        cx: &mut Context<Self>,
    ) {
        if let Some(form) = &mut self.testing_form {
            change(form);
            cx.notify();
        }
    }

    /// "Neste computador" or "Endereço fixo": the field asks for the other.
    pub(super) fn set_local(&mut self, local: bool, cx: &mut Context<Self>) {
        let hint = Translate::t(
            &**cx,
            if local {
                "skills.testing.portPlaceholder"
            } else {
                "skills.testing.urlPlaceholder"
            },
        );
        let Some(form) = self.testing_form.as_mut().filter(|form| form.local != local) else {
            return;
        };
        form.local = local;
        form.address.update(cx, |input, cx| {
            input.set_placeholder(hint, cx);
            input.set_text(if local { "3000" } else { "" }, cx);
        });
        cx.notify();
    }

    pub(super) fn testing_change(
        &mut self,
        change: TestingChange,
        picked: Option<String>,
        done: SharedString,
        cx: &mut Context<Self>,
    ) {
        self.testing_write(
            move |api, root, task| api.testing_change(root, task, &change),
            picked,
            done,
            cx,
        );
    }

    pub(super) fn testing_write(
        &mut self,
        write: impl FnOnce(&DesktopApi, &str, &str) -> Result<(), ApiError> + Send + 'static,
        picked: Option<String>,
        done: SharedString,
        cx: &mut Context<Self>,
    ) {
        let (Some(root), Some(task)) = (self.root.clone(), self.task.clone()) else {
            return;
        };
        let api = self.api.clone();
        self.busy = true;
        cx.notify();
        self._work = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    // On the computer that has the checkout.
                    let (api, root) = TaskPlace::reach(&root, api)?;
                    write(&api, &root, &task)
                })
                .await;
            let _ = this.update(cx, |skills, cx| {
                skills.busy = false;
                match result {
                    Ok(()) => {
                        Toaster::success(done, cx);
                        skills.testing_form = None;
                        if skills.section == Section::Testing {
                            skills.picked = picked;
                        }
                        skills.refresh(cx);
                    }
                    Err(error) => {
                        let fallback = Translate::t(&**cx, "skills.testing.saveError");
                        Toaster::error(super::message(&error, fallback), cx);
                    }
                }
                cx.notify();
            });
        }));
    }

    /// The form as a change, or what is missing in it.
    fn written(&self, form: &TestingForm, cx: &gpui::App) -> Result<TestingChange, &'static str> {
        let text = |input: &Entity<TextInput>| input.read(cx).text().trim().to_string();
        let name = text(&form.name);
        if form.kind != Kind::Never && name.is_empty() {
            return Err("skills.testing.nameRequired");
        }
        let previous = form.previous.clone();
        let list = lines(&form.list.read(cx).text());
        Ok(match form.kind {
            // Its own way: a password never goes in the file (`account.rs`).
            Kind::Account => return Err("skills.testing.saveError"),
            Kind::Never => TestingChange::SaveNever { never: list },
            Kind::Flow if list.is_empty() => return Err("skills.testing.stepsRequired"),
            Kind::Flow => TestingChange::SaveFlow {
                previous,
                flow: TestFlow {
                    name,
                    environment: form.environment.clone(),
                    when_changed: split_list(&text(&form.when_changed)),
                    steps: list,
                },
            },
            Kind::Environment => {
                let address = text(&form.address);
                let address = if form.local {
                    TestAddress::Local {
                        command: text(&form.start),
                        port: address
                            .parse()
                            .ok()
                            .filter(|port| *port > 0)
                            .ok_or("skills.testing.portInvalid")?,
                    }
                } else {
                    let url = if address.contains("://") {
                        address
                    } else {
                        format!("https://{address}")
                    };
                    dcc_core::domain::browser::validate_browser_url(&url)
                        .map_err(|_| "skills.testing.urlInvalid")?;
                    TestAddress::Url { url }
                };
                TestingChange::SaveEnvironment {
                    previous,
                    environment: TestEnvironment {
                        name,
                        address,
                        production: form.production && !form.local,
                    },
                }
            }
        })
    }

    pub(super) fn save_testing(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.testing_form.as_ref().filter(|_| !self.busy) else {
            return;
        };
        if form.kind == Kind::Account {
            self.save_account(cx);
            return;
        }
        let change = match self.written(form, cx) {
            Ok(change) => change,
            Err(problem) => {
                Toaster::error(Translate::t(&**cx, problem), cx);
                return;
            }
        };
        let (key, name) = match &change {
            TestingChange::SaveEnvironment { environment, .. } => {
                (environment_key(&environment.name), environment.name.clone())
            }
            TestingChange::SaveFlow { flow, .. } => (flow_key(&flow.name), flow.name.clone()),
            _ => (
                NEVER.to_string(),
                Translate::t(&**cx, "skills.testing.never").to_string(),
            ),
        };
        let done = self.said("skills.testing.saved", name, cx);
        self.testing_change(change, Some(key), done, cx);
    }

    pub(super) fn said(&self, key: &str, name: String, cx: &Context<Self>) -> SharedString {
        Translate::t_with(&**cx, key, &Args::default().with("name", name))
    }

    pub(super) fn delete_testing(&mut self, kind: Kind, name: &str, cx: &mut Context<Self>) {
        let name = name.to_string();
        if kind == Kind::Account {
            self.delete_account(name, cx);
            return;
        }
        let done = self.said("skills.testing.deleted", name.clone(), cx);
        let change = match kind {
            Kind::Environment => TestingChange::DeleteEnvironment { name },
            Kind::Flow => TestingChange::DeleteFlow { name },
            Kind::Account => TestingChange::DeleteAccount { name },
            Kind::Never => TestingChange::SaveNever { never: Vec::new() },
        };
        self.testing_change(change, None, done, cx);
    }

    pub(super) fn answer_draft(&mut self, accept: bool, cx: &mut Context<Self>) {
        let (change, done) = if accept {
            (TestingChange::AcceptDraft, "skills.testing.draftSaved")
        } else {
            (TestingChange::DiscardDraft, "skills.testing.draftDiscarded")
        };
        let done = Translate::t(&**cx, done);
        self.testing_change(change, None, done, cx);
    }

    /// "Montar com o agente".
    pub(super) fn ask_for_draft(&mut self, cx: &mut Context<Self>) {
        let language = Translate::t(&**cx, "skills.testing.language");
        self.ask_agent(draft_prompt(&language), cx);
    }

    /// "Testar agora".
    pub(super) fn ask_for_test(&mut self, flow: &TestFlow, cx: &mut Context<Self>) {
        let text = self.said("skills.testing.testNowPrompt", flow.name.clone(), cx);
        self.ask_agent(text.to_string(), cx);
    }

    pub(super) fn ask_agent(&mut self, text: String, cx: &mut Context<Self>) {
        // The one on screen: a member writes in its own checkout.
        if let Some(task) = self.task_place().map(|place| place.task.clone()) {
            cx.emit(SkillsEvent::AskAgent { task, text });
        }
    }
}
