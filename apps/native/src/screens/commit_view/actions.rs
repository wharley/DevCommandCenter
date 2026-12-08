//! What the commit's buttons do: cherry-pick and revert after the strip's
//! confirmation (⌘↩), abort a stopped one, a branch here, the hash and the
//! message to the clipboard, the commit to the agent, a parent (⌘[).

use std::collections::HashSet;

use dcc_core::domain::git_history::{CommitAction, CommitActionOutcome, RefusedReason};
use gpui::{AppContext, ClipboardItem, Context, Window};

use super::{CommitView, CommitViewEvent, Strip};
use crate::data::desktop_api::ApiError;
use crate::i18n::{Args, Translate};
use crate::ui::Toaster;
use crate::ui::text_input::{TextInput, TextInputEvent};

pub(crate) fn short(sha: &str) -> String {
    sha.chars().take(7).collect()
}

/// The prompt "✦ Perguntar ao agente" leaves in the composer.
pub(crate) fn agent_prompt(sha: &str, subject: &str, english: bool) -> String {
    let short = short(sha);
    if english {
        format!("Look at commit {short} (\"{subject}\") in this task's history: ")
    } else {
        format!("Veja o commit {short} (\"{subject}\") no histórico desta tarefa: ")
    }
}

/// What the agent is asked when a cherry-pick or revert stopped on conflicts.
pub(crate) fn conflict_prompt(
    action: CommitAction,
    sha: &str,
    files: &[String],
    english: bool,
) -> String {
    let verb = match action {
        CommitAction::CherryPick => "cherry-pick",
        CommitAction::Revert => "revert",
    };
    let short = short(sha);
    let list = files.join(", ");
    if english {
        format!(
            "The {verb} of {short} in this task stopped on conflicts in: {list}. Resolve them keeping the intent of both sides, then `git add` the files and run `git {verb} --continue --no-edit`."
        )
    } else {
        format!(
            "O {verb} de {short} nesta tarefa parou em conflitos em: {list}. Resolva mantendo a intenção dos dois lados, depois rode `git add` nos arquivos e `git {verb} --continue --no-edit`."
        )
    }
}

impl CommitView {
    /// "Cherry-pick nesta tarefa" / "Reverter nesta tarefa": asks first.
    pub(crate) fn ask(&mut self, action: CommitAction, cx: &mut Context<Self>) {
        if matches!(self.strip, Some(Strip::Running(_))) {
            return;
        }
        self.strip = Some(Strip::Confirm(action));
        cx.notify();
    }

    /// ⌘↩: what the strip asks, done.
    pub(crate) fn confirm(&mut self, cx: &mut Context<Self>) {
        match &self.strip {
            Some(Strip::Confirm(action)) => self.run(*action, cx),
            Some(Strip::Branch(input)) => {
                let name = input.read(cx).text().trim().to_string();
                self.create_branch(name, cx);
            }
            _ => {}
        }
    }

    /// Esc: the strip goes; with none, back to the Chat.
    pub(crate) fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.strip {
            Some(Strip::Running(_)) => {}
            // A conflict stays until it is resolved or aborted.
            Some(Strip::Outcome(_, CommitActionOutcome::Conflicted { .. })) => {}
            Some(_) => {
                self.strip = None;
                self._branch = None;
                window.focus(&self.focus, cx);
                cx.notify();
            }
            None => cx.emit(CommitViewEvent::Back),
        }
    }

    pub(crate) fn run(&mut self, action: CommitAction, cx: &mut Context<Self>) {
        let Some(api) = self.api() else {
            self.strip = Some(Strip::Failed(cx.t("native.desktopClosed").to_string()));
            cx.notify();
            return;
        };
        self.strip = Some(Strip::Running(action));
        let (root, sha) = (self.root.clone(), self.sha.clone());
        self._action = Some(cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move {
                    let outcome = api.git_commit_action(&root, &sha, action);
                    // "há N mudanças não commitadas": how many.
                    let dirty = match &outcome {
                        Ok(CommitActionOutcome::Refused {
                            reason: RefusedReason::DirtyTree,
                        }) => dcc_infra::workspace_git::read_workspace_git_status(&root)
                            .map(|status| {
                                status
                                    .staged
                                    .iter()
                                    .chain(&status.unstaged)
                                    .map(|entry| entry.path.clone())
                                    .collect::<HashSet<_>>()
                                    .len()
                            })
                            .unwrap_or(0),
                        _ => 0,
                    };
                    (outcome, dirty)
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                let (outcome, dirty) = done;
                view.dirty = dirty;
                view.strip = Some(match outcome {
                    Ok(outcome) => {
                        if matches!(
                            outcome,
                            CommitActionOutcome::Landed { .. }
                                | CommitActionOutcome::Conflicted { .. }
                        ) {
                            cx.emit(CommitViewEvent::HistoryChanged);
                        }
                        Strip::Outcome(action, outcome)
                    }
                    Err(ApiError::DesktopClosed) => {
                        Strip::Failed(cx.t("native.desktopClosed").to_string())
                    }
                    Err(error) => Strip::Failed(error.to_string()),
                });
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// "Abortar": back to before the cherry-pick or revert.
    pub(crate) fn abort(&mut self, action: CommitAction, cx: &mut Context<Self>) {
        let Some(api) = self.api() else {
            return;
        };
        let root = self.root.clone();
        self._action = Some(cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move { api.git_abort_commit_action(&root, action) })
                .await;
            let _ = this.update(cx, |view, cx| {
                match done {
                    Ok(()) => {
                        view.strip = None;
                        Toaster::success(cx.t("commitView.aborted"), cx);
                        cx.emit(CommitViewEvent::HistoryChanged);
                    }
                    Err(error) => view.strip = Some(Strip::Failed(error.to_string())),
                }
                cx.notify();
            });
        }));
    }

    /// "Concluir": the conflicts resolved, the action makes its commit.
    pub(crate) fn finish(&mut self, action: CommitAction, cx: &mut Context<Self>) {
        let Some(api) = self.api() else {
            return;
        };
        let root = self.root.clone();
        self.strip = Some(Strip::Running(action));
        self._action = Some(cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move { api.git_finish_commit_action(&root, action) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.strip = Some(match done {
                    Ok(outcome) => {
                        cx.emit(CommitViewEvent::HistoryChanged);
                        Strip::Outcome(action, outcome)
                    }
                    Err(error) => Strip::Failed(error.to_string()),
                });
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// "✦ Resolver com o agente": the files and how to finish, in the composer.
    pub(crate) fn resolve_with_agent(
        &mut self,
        action: CommitAction,
        files: &[String],
        cx: &mut Context<Self>,
    ) {
        let english = matches!(
            cx.global::<crate::i18n::I18n>().locale(),
            crate::i18n::Locale::En
        );
        cx.emit(CommitViewEvent::AskAgent(conflict_prompt(
            action, &self.sha, files, english,
        )));
    }

    pub(crate) fn open_conflict(&mut self, path: String, cx: &mut Context<Self>) {
        cx.emit(CommitViewEvent::OpenFile {
            root: self.root.clone(),
            path,
        });
    }

    /// "Criar branch aqui": the strip asks the name.
    pub(crate) fn ask_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = cx.t("commitView.branchPlaceholder");
        let input = cx.new(|cx| TextInput::new(window, cx).with_placeholder(placeholder));
        self._branch =
            Some(cx.subscribe_in(
                &input,
                window,
                |view, input, event, window, cx| match event {
                    TextInputEvent::Submitted => {
                        let name = input.read(cx).text().trim().to_string();
                        view.create_branch(name, cx);
                    }
                    TextInputEvent::Cancelled => view.back(window, cx),
                    _ => {}
                },
            ));
        input.update(cx, |input, cx| input.focus_and_select_all(window, cx));
        self.strip = Some(Strip::Branch(input));
        cx.notify();
    }

    fn create_branch(&mut self, name: String, cx: &mut Context<Self>) {
        if name.is_empty() {
            return;
        }
        let Some(api) = self.api() else {
            return;
        };
        let (root, sha) = (self.root.clone(), self.sha.clone());
        self._action = Some(cx.spawn(async move |this, cx| {
            let wanted = name.clone();
            let done = cx
                .background_executor()
                .spawn(async move { api.git_create_branch(&root, &wanted, &sha) })
                .await;
            let _ = this.update(cx, |view, cx| {
                match done {
                    Ok(()) => {
                        view.strip = None;
                        view._branch = None;
                        Toaster::success(
                            cx.t_with(
                                "commitView.branchCreated",
                                &Args::default().with("name", name),
                            ),
                            cx,
                        );
                        cx.emit(CommitViewEvent::HistoryChanged);
                    }
                    Err(error) => {
                        Toaster::error_with(cx.t("commitView.branchFailed"), error.to_string(), cx)
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn copy_hash(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(self.sha.clone()));
        Toaster::success(cx.t("commitView.hashCopied"), cx);
    }

    pub(crate) fn copy_message(&mut self, cx: &mut Context<Self>) {
        let Some(detail) = self.detail() else {
            return;
        };
        let message = if detail.body.trim().is_empty() {
            detail.commit.subject.clone()
        } else {
            format!("{}\n\n{}", detail.commit.subject, detail.body.trim_end())
        };
        cx.write_to_clipboard(ClipboardItem::new_string(message));
        Toaster::success(cx.t("commitView.messageCopied"), cx);
    }

    pub(crate) fn ask_agent(&mut self, cx: &mut Context<Self>) {
        let Some(detail) = self.detail() else {
            return;
        };
        let english = matches!(
            cx.global::<crate::i18n::I18n>().locale(),
            crate::i18n::Locale::En
        );
        let prompt = agent_prompt(&self.sha, &detail.commit.subject, english);
        cx.emit(CommitViewEvent::AskAgent(prompt));
    }

    pub(crate) fn new_task(&mut self, cx: &mut Context<Self>) {
        cx.emit(CommitViewEvent::NewTaskFrom {
            root: self.root.clone(),
            sha: self.sha.clone(),
        });
    }

    /// ⌘[: the first parent, in this view.
    pub(crate) fn open_parent(&mut self, cx: &mut Context<Self>) {
        if let Some(parent) = self
            .detail()
            .and_then(|detail| detail.commit.parents.first())
            .cloned()
        {
            self.show(parent, cx);
        }
    }

    /// "Abrir commit": the one the action created.
    pub(crate) fn open_created(&mut self, cx: &mut Context<Self>) {
        if let Some(Strip::Outcome(_, CommitActionOutcome::Landed { sha })) = &self.strip {
            let sha = sha.clone();
            self.show(sha, cx);
        }
    }
}
