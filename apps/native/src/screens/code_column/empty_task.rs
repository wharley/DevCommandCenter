//! A task with nothing to deliver opens on its files: "Mudanças" would only
//! say there are none. The person's tab stays what it was (the next task
//! with changes opens on them). As soon as "Mudanças" has anything to show
//! (a changed file, a turn to undo, a child to review, the pull request,
//! a failure, a pull from the remote), it shows, and stays for that task.

use gpui::Context;

use super::{CodeColumn, CodeColumnTab, Loaded};
use crate::data::delivery_rail::Standing;

impl CodeColumn {
    /// The tab drawn: "Arquivos" in place of an empty "Mudanças".
    pub(crate) fn shown_tab(&self) -> CodeColumnTab {
        // A conversation without a project has only files.
        if self.without_project
            || self.tab == CodeColumnTab::Changes && self.files_while_empty == Some(true)
        {
            CodeColumnTab::Files
        } else {
            self.tab
        }
    }

    /// While "Mudanças" is empty, the files show; once it has something,
    /// it shows for the rest of the task.
    pub(crate) fn settle_empty_task(&mut self, cx: &mut Context<Self>) {
        if self.files_while_empty == Some(false) || self.tab != CodeColumnTab::Changes {
            return;
        }
        // Until the status and the branch are read, nothing changes.
        let Some(status) = self.status.as_ref() else {
            return;
        };
        if matches!(self.changes.branch, Loaded::Pending) {
            return;
        }
        let empty = status.behind_of_remote_count == 0
            && self.other_projects_unchanged()
            && self.delivery_rail(self.commit_mode()).standing == Standing::Idle
            && self.turn.count().unwrap_or(0) == 0
            && super::delegation::delegation_rows(self, cx).is_empty()
            && super::review::failure_section(self, cx).is_none()
            && super::review::review_section(self, cx).is_none()
            && super::review::threads_section(self, cx).is_none()
            && super::review::pipeline_section(self, cx).is_none();
        self.files_while_empty = Some(empty);
    }

    /// The task on screen is a conversation without a project.
    pub(crate) fn set_without_project(&mut self, without: bool, cx: &mut Context<Self>) {
        if self.without_project != without {
            self.without_project = without;
            cx.notify();
        }
    }

    /// The person asked for "Mudanças" themself: it shows, empty or not.
    pub(crate) fn changes_asked(&mut self, cx: &mut Context<Self>) {
        if self.files_while_empty != Some(false) {
            self.files_while_empty = Some(false);
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, WindowAppearance};

    use super::super::{CodeColumn, CodeColumnTab};
    use crate::test_support::git_checkout;
    use crate::theme::{Theme, ThemePreference};

    fn shown(column: &gpui::Entity<CodeColumn>, cx: &mut gpui::VisualTestContext) -> CodeColumnTab {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.update(|_, cx| column.read(cx).shown_tab())
    }

    #[gpui::test]
    fn a_task_with_nothing_to_deliver_opens_on_its_files(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
            crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        });
        let clean = git_checkout(&[("README.md", "hi")]);
        let (column, cx) = cx.add_window_view(|_, cx| CodeColumn::new(CodeColumnTab::Changes, cx));
        let root = clean.path().to_string_lossy().into_owned();
        column.update(cx, |column, cx| column.set_root(Some(root), cx));
        cx.run_until_parked();
        assert_eq!(shown(&column, cx), CodeColumnTab::Files);
        // The person's tab is still "Mudanças" for the next task.
        assert_eq!(
            cx.update(|_, cx| column.read(cx).tab),
            CodeColumnTab::Changes
        );
        // Asking for "Mudanças" shows it, empty.
        column.update(cx, |column, cx| column.set_tab(CodeColumnTab::Changes, cx));
        assert_eq!(shown(&column, cx), CodeColumnTab::Changes);

        // A task with changes opens on them.
        let dirty = git_checkout(&[("a.rs", "a")]);
        std::fs::write(dirty.path().join("a.rs"), "b").unwrap();
        let root = dirty.path().to_string_lossy().into_owned();
        column.update(cx, |column, cx| column.set_root(Some(root), cx));
        cx.run_until_parked();
        assert_eq!(shown(&column, cx), CodeColumnTab::Changes);

        // An empty task that gets an edit shows it, and stays there.
        let later = git_checkout(&[("b.rs", "b")]);
        let root = later.path().to_string_lossy().into_owned();
        column.update(cx, |column, cx| column.set_root(Some(root), cx));
        cx.run_until_parked();
        assert_eq!(shown(&column, cx), CodeColumnTab::Files);
        std::fs::write(later.path().join("b.rs"), "c").unwrap();
        column.update(cx, |column, cx| column.refresh_git(cx));
        cx.run_until_parked();
        assert_eq!(shown(&column, cx), CodeColumnTab::Changes);
    }

    #[gpui::test]
    fn a_conversation_without_a_project_has_only_files(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
            crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        });
        let dirty = git_checkout(&[("a.md", "a")]);
        std::fs::write(dirty.path().join("a.md"), "b").unwrap();
        let root = dirty.path().to_string_lossy().into_owned();
        let (column, cx) = cx.add_window_view(|_, cx| CodeColumn::new(CodeColumnTab::Changes, cx));
        column.update(cx, |column, cx| {
            column.set_without_project(true, cx);
            column.set_root(Some(root), cx);
        });
        cx.run_until_parked();
        assert_eq!(shown(&column, cx), CodeColumnTab::Files);
        // The next task finds the person's tab as it was.
        column.update(cx, |column, cx| column.set_without_project(false, cx));
        assert_eq!(shown(&column, cx), CodeColumnTab::Changes);
    }
}
