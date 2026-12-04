//! What the list reads: each card's diff when it comes near the viewport,
//! and the branch against its base (every ten seconds while "Mudanças"
//! shows). Plus the toggles that change which cards are on screen.

use gpui::{AppContext, Context};

use super::super::{CodeColumn, Loaded};
use super::{CardDiff, ChangeGroup, Scope};
use crate::screens::diff_view::DiffView;

impl CodeColumn {
    /// A change's diff on the stage (`onOpenExpandedPreview`).
    pub(crate) fn open_change(&mut self, at: usize, cx: &mut Context<Self>) {
        self.open_change_focused(at, false, cx)
    }

    /// The card's badge: the diff lands on the file's first open conversation.
    pub(crate) fn open_change_focused(&mut self, at: usize, focus: bool, cx: &mut Context<Self>) {
        let (Some(root), Some(card)) = (self.root.clone(), self.changes.cards.get(at)) else {
            return;
        };
        let base = (card.group == ChangeGroup::Committed)
            .then(|| self.changes.base_branch())
            .flatten();
        cx.emit(super::super::CodeColumnEvent::OpenDiff(
            crate::screens::stage::DiffRequest {
                root,
                path: card.entry.path.clone(),
                name: card.entry.name.clone(),
                status: card.entry.status.clone(),
                scope: card.group.preview_scope(),
                base,
                from_changes: true,
                review: self.review_request(&card.entry.path, focus, None),
            },
        ));
    }

    /// The change on the stage, marked in the tree.
    pub fn set_open_diff(
        &mut self,
        open: Option<(
            dcc_core::domain::workspace_git::WorkspaceGitPreviewScope,
            String,
        )>,
        cx: &mut Context<Self>,
    ) {
        if self.open_diff != open {
            self.open_diff = open;
            cx.notify();
        }
    }

    pub(crate) fn toggle_card(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(card) = self.changes.cards.get_mut(at) {
            card.open = !card.open;
            cx.notify();
        }
    }

    pub(crate) fn toggle_all_cards(&mut self, cx: &mut Context<Self>) {
        let scope = self.review_scope();
        if scope == Scope::LastTurn {
            return self.toggle_turn_cards(cx);
        }
        let open = !self.changes.cards_open(scope);
        self.changes.set_all_open(scope, open);
        cx.notify();
    }

    pub(crate) fn toggle_group(&mut self, group: ChangeGroup, cx: &mut Context<Self>) {
        let open = match group {
            ChangeGroup::Staged => &mut self.changes.staged_open,
            ChangeGroup::Unstaged => &mut self.changes.unstaged_open,
            ChangeGroup::Committed => return,
        };
        *open = !*open;
        if *open {
            self.changes.remount(&[group]);
        }
        cx.notify();
    }

    pub(crate) fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        if self.review_scope() != scope {
            self.changes.picked = Some(scope);
            let groups: &[ChangeGroup] = match scope {
                Scope::Working => &[ChangeGroup::Staged, ChangeGroup::Unstaged],
                Scope::LastTurn => &[],
                Scope::Branch => &[ChangeGroup::Committed],
            };
            self.changes.remount(groups);
            cx.notify();
        } else if self.changes.picked.is_none() {
            self.changes.picked = Some(scope);
        }
    }

    pub(crate) fn cycle_changes_layout(&mut self, cx: &mut Context<Self>) {
        self.changes.layout = self.changes.layout.next();
        self.changes.closed.clear();
        if !self.changes.layout.rows() {
            self.changes.remount(&[
                ChangeGroup::Staged,
                ChangeGroup::Unstaged,
                ChangeGroup::Committed,
            ]);
        }
        cx.notify();
    }

    pub(crate) fn toggle_changes_folder(
        &mut self,
        group: ChangeGroup,
        path: &str,
        cx: &mut Context<Self>,
    ) {
        let key = (group, path.to_string());
        if !self.changes.closed.remove(&key) {
            self.changes.closed.insert(key);
        }
        cx.notify();
    }

    /// Shows the scrollbar and hides it once the list rests.
    pub(crate) fn changes_scrolled(&mut self, cx: &mut Context<Self>) {
        self.changes.scrolled_at = Some(std::time::Instant::now());
        self._scrollbar_fade = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(
                    crate::ui::scrollbar::SCROLLBAR_LINGER + std::time::Duration::from_millis(50),
                )
                .await;
            let _ = this.update(cx, |_, cx| cx.notify());
        }));
    }

    /// The first two cards of each group shown load without waiting to be
    /// drawn (`shouldEagerLoadReviewCard`).
    pub(crate) fn load_eager_diffs(&mut self, cx: &mut Context<Self>) {
        for at in self.changes.due(&self.changes.rows()) {
            self.load_diff(at, cx);
        }
    }

    /// Reads one card's diff (its two sides, then the diff off the UI thread).
    pub(crate) fn load_diff(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let Some(card) = self.changes.cards.get(at) else {
            return;
        };
        let (group, entry, dark) = (card.group, card.entry.clone(), self.changes.dark());
        let base = (group == ChangeGroup::Committed)
            .then(|| self.changes.base_branch())
            .flatten();
        let task = cx.spawn(async move |this, cx| {
            let (path, status) = (entry.path.clone(), entry.status.clone());
            let read_root = root.clone();
            let content = cx
                .background_executor()
                .spawn(async move {
                    dcc_infra::workspace_file_preview::file_preview_bytes(
                        &read_root,
                        &path,
                        &status,
                        &group.preview_scope(),
                        base.as_deref(),
                    )
                    .map(|(original, modified, inline)| {
                        crate::screens::file_preview::classify(&path, original, modified, inline)
                    })
                })
                .await;
            let _ = this.update(cx, |column, cx| {
                if column.root.as_deref() != Some(root.as_str()) {
                    return;
                }
                let Some(card) = column
                    .changes
                    .cards
                    .iter_mut()
                    .find(|card| card.same(group, &entry))
                else {
                    return;
                };
                if !matches!(card.diff, CardDiff::Loading(_)) {
                    return;
                }
                use crate::screens::file_preview::ChangePreview;
                card.diff = match content {
                    Ok(ChangePreview::Image { before, after }) => CardDiff::Image { before, after },
                    // A card stays small: a PDF says what it is, the stage draws it.
                    Ok(ChangePreview::Pdf { before, after }) => CardDiff::Binary {
                        before: before.map(|bytes| bytes.len() as u64),
                        after: after.map(|bytes| bytes.len() as u64),
                    },
                    Ok(ChangePreview::Binary { before, after }) => {
                        CardDiff::Binary { before, after }
                    }
                    Ok(ChangePreview::Text {
                        original, modified, ..
                    }) => {
                        let path = entry.path.clone();
                        let view = cx.new(|cx| {
                            DiffView::new(path, original, modified, dark, cx).annotatable()
                        });
                        card.annotate = Some(cx.subscribe(
                            &view,
                            |_, _, event: &crate::screens::diff_view::DiffViewEvent, cx| {
                                if let crate::screens::diff_view::DiffViewEvent::Annotate(request) =
                                    event
                                {
                                    cx.emit(super::super::CodeColumnEvent::Annotate(
                                        request.clone(),
                                    ));
                                }
                            },
                        ));
                        CardDiff::Ready(view)
                    }
                    Err(error) => CardDiff::Failed(error),
                };
                cx.notify();
            });
        });
        if let Some(card) = self.changes.cards.get_mut(at) {
            card.diff = CardDiff::Loading(task);
        }
    }

    /// `useWorkspaceGitBranchDiff`: the files the branch changed against its
    /// base (the conversation header counts them too, as the desktop's
    /// panel hoists the query).
    pub(crate) fn read_branch(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let db_path = self.db_path.clone();
        self._branch = Some(cx.spawn(async move |this, cx| {
            let path = root.clone();
            let diff = cx
                .background_executor()
                .spawn(async move {
                    dcc_infra::workspace_git::workspace_git_branch_diff(&db_path, &path).await
                })
                .await;
            let _ = this.update(cx, |column, cx| {
                if column.root.as_deref() != Some(root.as_str()) {
                    return;
                }
                match diff {
                    Ok(diff) => {
                        column.changes.sync_branch(diff, std::time::Instant::now());
                        if !column.changes.flashing.is_empty() {
                            // The shimmer stops by itself after its three sweeps.
                            cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(super::FLASH).await;
                                let _ = this.update(cx, |_, cx| cx.notify());
                            })
                            .detach();
                        }
                    }
                    // The desktop shows "—" and the empty branch on a failed read.
                    Err(error) => {
                        if matches!(column.changes.branch, Loaded::Pending) {
                            column.changes.branch = Loaded::Failed(error);
                        }
                    }
                }
                cx.notify();
            });
        }));
    }
}
