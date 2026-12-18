//! Blame in the editor: who wrote the caret's line, at its end (hidden
//! while typing); ⌘⌥B a gutter for the whole file with each change's age;
//! a card for a line with its commit, "Blame antes deste commit" (⌥[) and
//! the agent (⌘⌥A); ⌘⌥H the file's history. Read against the text on
//! screen, so what is not committed yet says so; read again once typing
//! stops. Only a file of the task's checkout has it (`with_blame`).

use std::time::Duration;

use dcc_core::domain::git_history::{Blame, BlameCommit};

use crate::data::task_git;
use crate::data::task_place::TaskPlace;
use gpui::{App, Context, KeyBinding, Task, actions};

use super::{FileView, FileViewEvent};

actions!(
    code_editor_blame,
    [ToggleBlame, BlameBefore, AskAboutLine, FileHistory]
);

pub(crate) fn bind_keys(cx: &mut App) {
    let context = Some(super::keys::CONTEXT);
    cx.bind_keys([
        KeyBinding::new("cmd-alt-b", ToggleBlame, context),
        KeyBinding::new("alt-[", BlameBefore, context),
        KeyBinding::new("cmd-alt-a", AskAboutLine, context),
        KeyBinding::new("cmd-alt-h", FileHistory, context),
    ]);
}

/// The text settles this long before the blame is read again.
const SETTLE: Duration = Duration::from_millis(1500);

/// What the editor's blame asks of the window.
#[derive(Clone, Debug, PartialEq)]
pub enum BlameEvent {
    OpenCommit { root: String, sha: String },
    AskAgent(String),
    FileHistory(String),
    ShowChanges,
}

/// One step of the card: a line's commit (none: not committed) and where
/// the line was in it, to go one commit further back.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CardStep {
    pub commit: Option<BlameCommit>,
    pub orig_line: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Card {
    /// The line (zero-based) the card is about.
    pub line: usize,
    /// The commit on the line, then each one before it asked for.
    pub steps: Vec<CardStep>,
    pub loading: bool,
}

pub(crate) struct BlameLayer {
    /// The task's folder as the app names it (a commit opens by it).
    pub root: String,
    /// Where the task lives: blame is read there.
    pub place: TaskPlace,
    pub data: Option<Blame>,
    /// The whole file's gutter (⌘⌥B).
    pub gutter: bool,
    pub card: Option<Card>,
    /// An edit a moment ago: the line's blame hides until it stops.
    pub typing: bool,
    _read: Option<Task<()>>,
    _wake: Option<Task<()>>,
    _before: Option<Task<()>>,
}

impl BlameLayer {
    /// Line `line`'s (zero-based) commit: `Some(None)` is not committed.
    pub fn at(&self, line: usize) -> Option<Option<&BlameCommit>> {
        let blame = self.data.as_ref()?;
        let hunk = blame.hunk_at(line as u32 + 1)?;
        Some(hunk.sha.as_deref().and_then(|sha| blame.commit(sha)))
    }

    /// Whether `line` starts a run of lines from one commit.
    pub fn starts_run(&self, line: usize) -> bool {
        self.data
            .as_ref()
            .and_then(|blame| blame.hunk_at(line as u32 + 1))
            .is_some_and(|hunk| hunk.start == line as u32 + 1)
            || line == 0
    }

    /// 0 (oldest in the file) to 1 (newest).
    pub fn age(&self, commit: &BlameCommit) -> f32 {
        let Some(blame) = &self.data else {
            return 1.0;
        };
        let (oldest, newest) = blame
            .commits
            .iter()
            .fold((i64::MAX, i64::MIN), |(lo, hi), c| {
                (lo.min(c.at), hi.max(c.at))
            });
        if newest <= oldest {
            return 1.0;
        }
        (commit.at - oldest) as f32 / (newest - oldest) as f32
    }
}

/// The request the agent gets about a line.
pub(crate) fn line_prompt(
    path: &str,
    line: usize,
    text: &str,
    commit: Option<&BlameCommit>,
    english: bool,
) -> String {
    let number = line + 1;
    let code = text.trim_end();
    match (commit, english) {
        (Some(c), false) => format!(
            "Sobre a linha {number} de `{path}` (commit {} \"{}\" de {}):\n```\n{code}\n```\n",
            &c.sha[..7.min(c.sha.len())],
            c.summary,
            c.author
        ),
        (Some(c), true) => format!(
            "About line {number} of `{path}` (commit {} \"{}\" by {}):\n```\n{code}\n```\n",
            &c.sha[..7.min(c.sha.len())],
            c.summary,
            c.author
        ),
        (None, false) => {
            format!("Sobre a linha {number} de `{path}` (ainda não commitada):\n```\n{code}\n```\n")
        }
        (None, true) => {
            format!("About line {number} of `{path}` (not committed yet):\n```\n{code}\n```\n")
        }
    }
}

fn english(cx: &App) -> bool {
    matches!(
        cx.global::<crate::i18n::I18n>().locale(),
        crate::i18n::Locale::En
    )
}

impl FileView {
    /// The file is the task's (at `root`): its blame is read where the
    /// task lives, this Mac or its machine.
    pub fn with_blame(
        mut self,
        root: String,
        task: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let Some(mut place) = TaskPlace::of(&root, None) else {
            return self;
        };
        place.task = task;
        self.blame = Some(BlameLayer {
            root,
            place,
            data: None,
            gutter: false,
            card: None,
            typing: false,
            _read: None,
            _wake: None,
            _before: None,
        });
        self.read_blame(Duration::ZERO, cx);
        self
    }

    pub(crate) fn read_blame(&mut self, after: Duration, cx: &mut Context<Self>) {
        let Some(layer) = self.blame.as_mut() else {
            return;
        };
        let (place, path) = (layer.place.clone(), self.path.clone());
        let text = self.buffer.text().to_string();
        let version = self.buffer.version;
        layer._read = Some(cx.spawn(async move |this, cx| {
            if !after.is_zero() {
                cx.background_executor().timer(after).await;
            }
            let read = cx
                .background_executor()
                .spawn(async move { task_git::blame(&place, &path, Some(&text), None) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.buffer.version != version {
                    return;
                }
                if let Some(layer) = view.blame.as_mut() {
                    // A file git does not know has no blame to show.
                    layer.data = read.ok();
                    cx.notify();
                }
            });
        }));
    }

    /// After an edit: hidden while typing, read again once it stops.
    pub(crate) fn blame_edited(&mut self, cx: &mut Context<Self>) {
        let Some(layer) = self.blame.as_mut() else {
            return;
        };
        layer.typing = true;
        layer.card = None;
        // Shows the line's blame again when the pause ends; the next edit
        // starts the pause over.
        layer._wake = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            let _ = this.update(cx, |view, cx| {
                if let Some(layer) = view.blame.as_mut() {
                    layer.typing = false;
                    cx.notify();
                }
            });
        }));
        self.read_blame(SETTLE, cx);
    }

    pub(crate) fn toggle_blame_gutter(&mut self, cx: &mut Context<Self>) {
        if let Some(layer) = self.blame.as_mut() {
            layer.gutter = !layer.gutter;
            cx.notify();
        }
    }

    /// The card for `line`, or none.
    pub(crate) fn open_blame_card(&mut self, line: Option<usize>, cx: &mut Context<Self>) {
        let Some(layer) = self.blame.as_mut() else {
            return;
        };
        layer._before = None;
        layer.card = line.and_then(|line| {
            let blame = layer.data.as_ref()?;
            let hunk = blame.hunk_at(line as u32 + 1)?;
            let commit = hunk
                .sha
                .as_deref()
                .and_then(|sha| blame.commit(sha))
                .cloned();
            Some(Card {
                line,
                steps: vec![CardStep {
                    commit,
                    orig_line: blame.orig_line(line as u32 + 1).unwrap_or(line as u32 + 1),
                }],
                loading: false,
            })
        });
        cx.notify();
    }

    /// ⌥[ / "Blame antes deste commit": who wrote the line before the
    /// commit the card shows (the caret's line when no card is open).
    pub(crate) fn blame_before(&mut self, cx: &mut Context<Self>) {
        if self
            .blame
            .as_ref()
            .is_some_and(|layer| layer.card.is_none())
        {
            let line = self.buffer.line_of(self.buffer.cursor());
            self.open_blame_card(Some(line), cx);
            return;
        }
        let Some(layer) = self.blame.as_mut() else {
            return;
        };
        let Some(card) = layer.card.as_mut() else {
            return;
        };
        let Some(step) = card.steps.last().cloned() else {
            return;
        };
        let Some(previous) = step.commit.as_ref().and_then(|c| c.previous.clone()) else {
            return;
        };
        card.loading = true;
        let place = layer.place.clone();
        layer._before = Some(cx.spawn(async move |this, cx| {
            let read =
                cx.background_executor()
                    .spawn(async move {
                        task_git::blame(&place, &previous.path, None, Some(&previous.sha))
                    })
                    .await;
            let _ = this.update(cx, |view, cx| {
                let Some(card) = view.blame.as_mut().and_then(|layer| layer.card.as_mut()) else {
                    return;
                };
                card.loading = false;
                if let Ok(blame) = read {
                    // The line's place then, or the file's last line.
                    let last = blame.hunks.last().map_or(1, |h| h.start + h.count - 1);
                    let line = step.orig_line.min(last).max(1);
                    if let Some(hunk) = blame.hunk_at(line) {
                        let commit = hunk
                            .sha
                            .as_deref()
                            .and_then(|sha| blame.commit(sha))
                            .cloned();
                        card.steps.push(CardStep {
                            commit,
                            orig_line: blame.orig_line(line).unwrap_or(line),
                        });
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The card's "Voltar": one step less.
    pub(crate) fn blame_forward(&mut self, cx: &mut Context<Self>) {
        if let Some(card) = self.blame.as_mut().and_then(|layer| layer.card.as_mut())
            && card.steps.len() > 1
        {
            card.steps.pop();
            cx.notify();
        }
    }

    /// ⌘⌥A / the card's "Perguntar ao agente": the line, its code and its
    /// commit in the composer.
    pub(crate) fn ask_about_line(&mut self, cx: &mut Context<Self>) {
        let Some(layer) = self.blame.as_ref() else {
            return;
        };
        let (line, commit) = match &layer.card {
            Some(card) => (
                card.line,
                card.steps.last().and_then(|step| step.commit.clone()),
            ),
            None => {
                let line = self.buffer.line_of(self.buffer.cursor());
                (line, layer.at(line).flatten().cloned())
            }
        };
        let text = self.buffer.line(line).to_string();
        let prompt = line_prompt(&self.path, line, &text, commit.as_ref(), english(cx));
        cx.emit(FileViewEvent::Blame(BlameEvent::AskAgent(prompt)));
    }

    pub(crate) fn open_blame_commit(&mut self, sha: String, cx: &mut Context<Self>) {
        let Some(layer) = self.blame.as_ref() else {
            return;
        };
        let root = layer.root.clone();
        cx.emit(FileViewEvent::Blame(BlameEvent::OpenCommit { root, sha }));
    }

    /// ⌘⌥H: this file in "Histórico".
    pub(crate) fn show_file_history(&mut self, cx: &mut Context<Self>) {
        if self.blame.is_some() {
            cx.emit(FileViewEvent::Blame(BlameEvent::FileHistory(
                self.path.clone(),
            )));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_gets_the_line_and_its_commit() {
        let commit = BlameCommit {
            sha: "3f2a91c0aa".into(),
            author: "Wharley".into(),
            email: String::new(),
            at: 0,
            summary: "fix: x".into(),
            previous: None,
        };
        assert_eq!(
            line_prompt("src/a.ts", 41, "  return x;  ", Some(&commit), false),
            "Sobre a linha 42 de `src/a.ts` (commit 3f2a91c \"fix: x\" de Wharley):\n```\n  return x;\n```\n"
        );
        assert!(line_prompt("a", 0, "y", None, true).contains("not committed yet"));
    }
}
