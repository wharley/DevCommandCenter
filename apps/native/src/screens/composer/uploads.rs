//! The field's files on their way to the task's machine
//! (`docs/mockups/arquivos-grandes-na-maquina.html`, local): they start the
//! moment they are attached, and a message sent before they are there waits
//! for them, in its own conversation, whatever is on screen meanwhile.
//! Nothing of it for a task of this Mac.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use gpui::{App, Context, Task};

use super::launch::Launch;
use super::{Busy, Composer, ComposerEvent};
use crate::data::machine_files::{Going, State};
use crate::ui::text_area::Chip;

const ASK_EVERY: Duration = Duration::from_millis(400);
/// A small file is there before this: its row would only flash.
const SHOWN_AFTER: Duration = Duration::from_millis(600);

/// What the files were waited for.
pub(super) enum After {
    Launch(Launch),
    /// `/btw …`, asked in the panel beside its conversation: it also waits
    /// for that one to be on screen.
    Ask(String),
    /// The quick composer's launch, once its host can have the files.
    Quick(Box<super::QuickTurn>),
}

/// The files of one conversation's field.
#[derive(Clone, Default, PartialEq, Eq)]
struct Field {
    machine: Option<String>,
    key: Option<String>,
    paths: Vec<String>,
}

/// A message sent, waiting for its files.
struct Waiting {
    busy: Busy,
    text: String,
    _until: Task<()>,
}

#[derive(Default)]
pub(crate) struct Uploads {
    field: Field,
    /// As last heard; the ones not heard of yet are missing.
    going: Vec<Going>,
    since: Option<Instant>,
    /// Every path once found on this Mac: one that was moved since is still
    /// this Mac's, not the machine's, and its row has to say it is gone.
    own: HashSet<String>,
    follow: Option<Task<()>>,
    /// By conversation.
    waiting: HashMap<String, Waiting>,
}

impl Uploads {
    /// What the strip shows: every file that cannot go, and the ones on
    /// their way for long enough to be worth a row.
    pub(super) fn shown(&self) -> Vec<&Going> {
        let long = self.since.is_some_and(|at| at.elapsed() >= SHOWN_AFTER);
        self.going
            .iter()
            .filter(|file| match file.state {
                State::There => false,
                State::Failed => true,
                _ => long,
            })
            .collect()
    }

    pub(super) fn machine(&self) -> Option<&str> {
        self.field.machine.as_deref()
    }

    /// How many files the message in the field waits for.
    pub(super) fn left(&self) -> usize {
        self.going
            .iter()
            .filter(|file| file.state != State::There)
            .count()
    }
}

impl Composer {
    /// The field's files of this Mac, each once.
    fn own_files(&self, cx: &App) -> Vec<String> {
        let mut paths: Vec<String> = Vec::new();
        for (_, chip) in self.input.read(cx).chips() {
            if let Chip::File(path) | Chip::Image(path) = chip
                && Path::new(&path).is_absolute()
                && !paths.contains(&path)
                && (self.uploads.own.contains(&path) || Path::new(&path).exists())
            {
                paths.push(path);
            }
        }
        paths
    }

    /// The field, its conversation or its machine changed: follows the files
    /// it has now, and gives up on the ones taken out of it.
    pub(super) fn sync_uploads(&mut self, cx: &mut Context<Self>) {
        let machine = self.machine().map(str::to_string);
        // The chips are only looked up on a machine's task.
        let paths = machine.as_ref().map(|_| self.own_files(cx));
        self.uploads.own.extend(paths.iter().flatten().cloned());
        let now = Field {
            machine,
            key: self.session.draft_key(),
            paths: paths.unwrap_or_default(),
        };
        // Written on after sending: it is not that message any more.
        if let Some(key) = &now.key
            && let Some(waiting) = self.uploads.waiting.get(key)
            && waiting.text != self.prompt(cx)
        {
            self.uploads.waiting.remove(key);
        }
        if now == self.uploads.field {
            return;
        }
        let before = std::mem::replace(&mut self.uploads.field, now);
        let now = &self.uploads.field;
        if (&before.machine, &before.key) == (&now.machine, &now.key) {
            let out: Vec<String> = (before.paths.into_iter())
                .filter(|path| !now.paths.contains(path))
                .collect();
            if let Some(api) = self.endpoint.clone().filter(|_| !out.is_empty()) {
                cx.background_executor()
                    .spawn(async move {
                        for path in out {
                            let _ = api.cancel_file(&path);
                        }
                    })
                    .detach();
            }
            self.uploads
                .going
                .retain(|file| now.paths.contains(&file.file));
        } else {
            self.uploads.going.clear();
        }
        self.follow_uploads(cx);
    }

    fn follow_uploads(&mut self, cx: &mut Context<Self>) {
        let paths = self.uploads.field.paths.clone();
        let Some(api) = self.endpoint.clone().filter(|_| !paths.is_empty()) else {
            self.uploads.follow = None;
            return;
        };
        self.uploads.since = Some(Instant::now());
        self.uploads.follow = Some(cx.spawn(async move |this, cx| {
            loop {
                let (api, paths) = (api.clone(), paths.clone());
                let answer = cx
                    .background_executor()
                    .spawn(async move { api.follow_files(&paths) })
                    .await;
                let over = this.update(cx, |this, cx| {
                    let Ok(going) = answer else { return false };
                    this.uploads.going = going;
                    cx.notify();
                    settled(&this.uploads.going)
                });
                if !matches!(over, Ok(false)) {
                    return;
                }
                cx.background_executor().timer(ASK_EVERY).await;
            }
        }));
    }

    /// Some file of the field is not on the machine yet.
    pub(super) fn files_going(&self) -> bool {
        let Uploads { field, going, .. } = &self.uploads;
        !field.paths.is_empty()
            && (going.len() < field.paths.len()
                || going.iter().any(|file| file.state != State::There))
    }

    /// Nothing is sent: a file cannot go, the machine is out of reach, or
    /// the message is already waiting.
    pub(super) fn uploads_hold(&self, _cx: &App) -> bool {
        self.waiting()
            || (self.uploads.going.iter())
                .any(|file| matches!(file.state, State::Failed | State::Away))
    }

    fn waiting_as(&self) -> Option<Busy> {
        let key = self.session.draft_key()?;
        self.uploads.waiting.get(&key).map(|waiting| waiting.busy)
    }

    /// The message in the field was sent, and waits for its files.
    pub(super) fn waiting(&self) -> bool {
        self.waiting_as().is_some()
    }

    /// The button that was pressed keeps turning, from the wait to the send.
    pub(super) fn going_as(&self, busy: Busy) -> bool {
        self.busy == Some(busy) || self.waiting_as() == Some(busy)
    }

    pub(super) fn ask_after_files(&mut self, question: String, cx: &mut Context<Self>) {
        self.wait_for_files(After::Ask(question), cx);
    }

    /// Does `after` once every file of the field is on the machine. One
    /// that cannot go stops it, and its row says why.
    pub(super) fn wait_for_files(&mut self, after: After, cx: &mut Context<Self>) {
        let (Some(key), Some(api)) = (self.session.draft_key(), self.endpoint.clone()) else {
            return;
        };
        let paths = self.uploads.field.paths.clone();
        let busy = match &after {
            After::Launch(launch) => launch.busy,
            After::Ask(_) | After::Quick(_) => Busy::Sending,
        };
        let text = self.prompt(cx);
        let waited = key.clone();
        let until = cx.spawn(async move |this, cx| {
            let going = loop {
                let (api, paths) = (api.clone(), paths.clone());
                let answer = cx
                    .background_executor()
                    .spawn(async move { api.follow_files(&paths) })
                    .await;
                match answer {
                    Ok(going) if settled(&going) => break going,
                    _ => cx.background_executor().timer(ASK_EVERY).await,
                }
            };
            let asks = matches!(after, After::Ask(_));
            while asks
                && matches!(
                    this.read_with(cx, |this, _| this.still_on(&Some(waited.clone()))),
                    Ok(false)
                )
            {
                cx.background_executor().timer(ASK_EVERY).await;
            }
            let _ = this.update(cx, |this, cx| {
                // Not the task itself: dropping it here would stop this.
                let Some(waiting) = this.uploads.waiting.remove(&waited) else {
                    return;
                };
                if going.iter().all(|file| file.state == State::There) {
                    if this.still_on(&Some(waited)) {
                        this.uploads.going = going;
                    }
                    match after {
                        After::Launch(launch) => this.leave(launch, true, cx),
                        After::Ask(question) => {
                            this.take_field(cx);
                            cx.emit(ComposerEvent::SideQuestion(question));
                        }
                        After::Quick(turn) => cx.emit(ComposerEvent::QuickSubmit(turn)),
                    }
                }
                cx.notify();
                waiting._until.detach();
            });
        });
        self.uploads.waiting.insert(
            key,
            Waiting {
                busy,
                text,
                _until: until,
            },
        );
        cx.notify();
    }

    /// The row's ✕ and "Remover": the file leaves the message.
    pub(super) fn remove_file(&mut self, file: &str, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            // From the end: what is before keeps its place.
            for (offset, chip) in input.chips().into_iter().rev() {
                if matches!(&chip, Chip::File(path) | Chip::Image(path) if path == file) {
                    input.remove_chip(offset, cx);
                }
            }
        });
    }
}

fn settled(going: &[Going]) -> bool {
    let failed = going.iter().any(|file| file.state == State::Failed);
    let on_the_way = |file: &Going| !matches!(file.state, State::There | State::Failed);
    failed && !going.iter().any(on_the_way) || going.iter().all(|file| file.state == State::There)
}
