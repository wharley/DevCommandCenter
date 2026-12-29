//! "Regras": what always holds in the project (`ProjectRule`), next to the
//! skills: the form's fields, and the writes — saved or deleted on the
//! desktop, which rewrites the agents' instruction files in the same step.

use dcc_core::domain::project_rules::ProjectRule;
use gpui::{AppContext, Context, Entity, Subscription, Window};

use super::Skills;
use crate::data::desktop_api::{ApiError, DesktopApi};
use crate::data::project_rules::joined;
use crate::data::task_place::TaskPlace;
use crate::i18n::{Args, Translate};
use crate::ui::Toaster;
use crate::ui::text_area::{TextArea, TextAreaEvent};
use crate::ui::text_input::{TextInput, TextInputEvent};

/// One rule being written; `name` empty for a new one.
pub(super) struct RuleForm {
    pub name: String,
    pub title: Entity<TextInput>,
    pub body: Entity<TextArea>,
    pub paths: Entity<TextInput>,
    pub when_changed: Entity<TextInput>,
    pub requires_changed: Entity<TextInput>,
    _events: Vec<Subscription>,
}

impl Skills {
    pub(super) fn open_rule(
        &mut self,
        rule: ProjectRule,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = |key: &str, cx: &Context<Self>| Translate::t(&**cx, key);
        let input = |text: String,
                     hint: gpui::SharedString,
                     window: &mut Window,
                     cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut input = TextInput::new(window, cx).with_placeholder(hint);
                input.set_text(text, cx);
                input
            })
        };
        let title = input(
            rule.title.clone(),
            t("skills.rules.titlePlaceholder", cx),
            window,
            cx,
        );
        let paths = input(
            joined(&rule.paths),
            t("skills.rules.pathsPlaceholder", cx),
            window,
            cx,
        );
        let when_changed = input(
            joined(&rule.when_changed),
            t("skills.rules.whenPlaceholder", cx),
            window,
            cx,
        );
        let requires_changed = input(
            joined(&rule.requires_changed),
            t("skills.rules.requiresPlaceholder", cx),
            window,
            cx,
        );
        let body_hint = t("skills.rules.bodyPlaceholder", cx);
        let body = cx.new(|cx| {
            let mut area = TextArea::new(window, cx)
                .with_placeholder(body_hint)
                .with_min_height(142.0);
            area.set_text(&rule.body, cx);
            area
        });
        let mut events: Vec<Subscription> = [&title, &paths, &when_changed, &requires_changed]
            .into_iter()
            .map(|field| {
                cx.subscribe(field, |skills, _, event: &TextInputEvent, cx| match event {
                    TextInputEvent::Submitted => skills.save_rule(cx),
                    TextInputEvent::Cancelled => skills.close_rule(cx),
                    _ => cx.notify(),
                })
            })
            .collect();
        events.push(cx.subscribe(
            &body,
            |skills, area, event: &TextAreaEvent, cx| match event {
                TextAreaEvent::Submitted => area.update(cx, |area, cx| area.insert("\n", cx)),
                TextAreaEvent::Cancelled => skills.close_rule(cx),
                _ => {}
            },
        ));
        window.focus(&gpui::Focusable::focus_handle(title.read(cx), cx), cx);
        self.rule_form = Some(RuleForm {
            name: rule.name,
            title,
            body,
            paths,
            when_changed,
            requires_changed,
            _events: events,
        });
        cx.notify();
    }

    pub(super) fn close_rule(&mut self, cx: &mut Context<Self>) {
        if !self.busy {
            self.rule_form = None;
            cx.notify();
        }
    }

    fn rule_write(
        &mut self,
        // The title to announce and, of a rule saved, its name.
        write: impl FnOnce(&DesktopApi, &str, &str) -> Result<(String, Option<String>), ApiError>
        + Send
        + 'static,
        fallback: &'static str,
        done: &'static str,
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
                    Ok((title, saved)) => {
                        let text =
                            Translate::t_with(&**cx, done, &Args::default().with("name", title));
                        if saved.is_some() && skills.section == super::Section::Rules {
                            skills.picked = saved;
                        }
                        Toaster::success(text, cx);
                        skills.rule_form = None;
                        skills.refresh(cx);
                    }
                    Err(error) => {
                        let fallback = Translate::t(&**cx, fallback);
                        Toaster::error(super::message(&error, fallback), cx);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn save_rule(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.rule_form else {
            return;
        };
        let text = |input: &Entity<TextInput>| input.read(cx).text().to_string();
        let rule = crate::data::project_rules::from_fields(
            &form.name,
            &text(&form.title),
            &form.body.read(cx).text(),
            &text(&form.paths),
            &text(&form.when_changed),
            &text(&form.requires_changed),
        );
        if rule.title.is_empty() {
            Toaster::error(Translate::t(&**cx, "skills.rules.titleRequired"), cx);
            return;
        }
        let title = rule.title.clone();
        self.rule_write(
            move |api, root, task| {
                api.rules_save(root, task, &rule)
                    .map(|name| (title, Some(name)))
            },
            "skills.rules.saveError",
            "skills.rules.saved",
            cx,
        );
    }

    pub(super) fn delete_rule(&mut self, rule: &ProjectRule, cx: &mut Context<Self>) {
        let (name, title) = (rule.name.clone(), rule.title.clone());
        self.rule_write(
            move |api, root, task| api.rules_delete(root, task, &name).map(|()| (title, None)),
            "skills.rules.deleteError",
            "skills.rules.deleted",
            cx,
        );
    }
}
