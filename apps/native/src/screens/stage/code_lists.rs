//! "Referências" and "Problemas" (B6) as tabs beside the open files, like a
//! commit from "Histórico": grouped by file, J/K walk, ↩ opens. They live
//! with the files (closing the files closes them) and only one of each is
//! kept: a new search replaces the last.

use std::collections::HashMap;

use gpui::{
    AnyElement, AppContext, Context, Entity, Focusable, IntoElement, KeyBinding, SharedString,
    Subscription, Window, actions, div, prelude::*, px,
};

use super::files::FileLoad;
use super::problems_view::ProblemsView;
use super::references_view::ReferencesView;
use super::{Stage, StageEvent};
use crate::data::lsp::Problem;
use crate::i18n::{Args, Translate};
use crate::screens::file_view::{BlameEvent, Place, Reference};
use crate::theme::ActiveTheme;
use crate::ui::Icon;

actions!(code_list, [ListNext, ListPrevious, ListOpen, ShowProblems]);

pub(crate) const CONTEXT: &str = "CodeList";

pub fn bind_keys(cx: &mut gpui::App) {
    let list = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("j", ListNext, list),
        KeyBinding::new("down", ListNext, list),
        KeyBinding::new("k", ListPrevious, list),
        KeyBinding::new("up", ListPrevious, list),
        KeyBinding::new("enter", ListOpen, list),
        KeyBinding::new("cmd-shift-m", ShowProblems, Some(super::CONTEXT)),
    ]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListKind {
    References,
    Problems,
}

/// What a list asks of the stage.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CodeListEvent {
    Open(Place),
    /// "Consertar" (one) or "Consertar todos com o agente".
    Fix(Vec<Problem>),
}

#[derive(Default)]
pub(crate) struct CodeLists {
    pub references: Option<Entity<ReferencesView>>,
    pub problems: Option<Entity<ProblemsView>>,
    /// The list in front of the files, if any.
    pub front: Option<ListKind>,
    /// The list in front takes the keyboard at the next frame.
    pub focus: bool,
    _references: Option<Subscription>,
    _problems: Option<Subscription>,
}

impl CodeLists {
    /// Where a list's tab sits after the files' tabs.
    pub fn position(&self, kind: ListKind) -> usize {
        match kind {
            ListKind::References => 0,
            ListKind::Problems => usize::from(self.references.is_some()),
        }
    }

    fn front_focus(&self, cx: &gpui::App) -> Option<gpui::FocusHandle> {
        match self.front? {
            ListKind::References => Some(self.references.as_ref()?.focus_handle(cx)),
            ListKind::Problems => Some(self.problems.as_ref()?.focus_handle(cx)),
        }
    }
}

impl Stage {
    /// ⇧F12's answer in its tab, in front.
    pub(crate) fn show_references(
        &mut self,
        from: Place,
        symbol: String,
        found: Vec<Reference>,
        outside: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(tabs) = self.files.as_mut() else {
            return;
        };
        let root = tabs.root.clone();
        let view = cx.new(|cx| ReferencesView::new(root, from, symbol, found, outside, cx));
        let subscription = cx.subscribe(&view, |stage, view, event: &CodeListEvent, cx| {
            let from = view.read(cx).from.clone();
            stage.on_list_event(event.clone(), Some(from), cx)
        });
        let tabs = self.files.as_mut().expect("tabs");
        tabs.lists.references = Some(view);
        tabs.lists._references = Some(subscription);
        self.bring_list(ListKind::References, cx);
    }

    /// The checkout's problems in their tab (made once), in front.
    pub(crate) fn show_problems(&mut self, cx: &mut Context<Self>) {
        let Some(tabs) = self.files.as_mut() else {
            return;
        };
        if tabs.lists.problems.is_none() {
            let root = tabs.root.clone();
            let view = cx.new(|cx| ProblemsView::new(root, cx));
            let subscription = cx.subscribe(&view, |stage, _, event: &CodeListEvent, cx| {
                stage.on_list_event(event.clone(), None, cx)
            });
            let tabs = self.files.as_mut().expect("tabs");
            tabs.lists.problems = Some(view);
            tabs.lists._problems = Some(subscription);
        }
        self.bring_list(ListKind::Problems, cx);
    }

    /// The turn's recap, "Ver Problemas": that checkout's list, its first
    /// file opened when no tab of the checkout is.
    pub(crate) fn show_problems_at(
        &mut self,
        root: String,
        path: String,
        line: u32,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.files.as_ref().is_none_or(|tabs| tabs.root != root) {
            self.open_file(root, path, Some(line), window, cx);
        }
        self.show_problems(cx);
    }

    pub(crate) fn bring_list(&mut self, kind: ListKind, cx: &mut Context<Self>) {
        let Some(tabs) = self.files.as_mut() else {
            return;
        };
        tabs.lists.front = Some(kind);
        tabs.lists.focus = true;
        self.chat_active = false;
        cx.notify();
    }

    /// A list's X: the file behind it comes back.
    pub(crate) fn close_list(&mut self, kind: ListKind, cx: &mut Context<Self>) {
        let Some(tabs) = self.files.as_mut() else {
            return;
        };
        match kind {
            ListKind::References => {
                tabs.lists.references = None;
                tabs.lists._references = None;
            }
            ListKind::Problems => {
                tabs.lists.problems = None;
                tabs.lists._problems = None;
            }
        }
        if tabs.lists.front == Some(kind) {
            tabs.lists.front = None;
            self.focus_editor = true;
        }
        cx.notify();
    }

    fn on_list_event(&mut self, event: CodeListEvent, from: Option<Place>, cx: &mut Context<Self>) {
        match event {
            // From the references, ⌃- comes back to where ⇧F12 was pressed.
            CodeListEvent::Open(place) => match from {
                Some(from) => self.on_lsp_event(
                    crate::screens::file_view::LspEvent::Jump { from, to: place },
                    cx,
                ),
                None => self.go_to_place(place, cx),
            },
            CodeListEvent::Fix(problems) => {
                let prompt = self.fix_prompt(&problems, cx);
                cx.emit(StageEvent::Blame(BlameEvent::AskAgent(prompt)));
            }
        }
    }

    /// The request for the composer, with each file's text as it is on
    /// screen (an unsaved edit included).
    fn fix_prompt(&self, problems: &[Problem], cx: &Context<Self>) -> String {
        let Some(tabs) = self.files.as_ref() else {
            return String::new();
        };
        let mut texts: HashMap<String, String> = HashMap::new();
        for problem in problems {
            if texts.contains_key(&problem.path) {
                continue;
            }
            let open = tabs
                .files
                .iter()
                .find(|file| file.path == problem.path)
                .and_then(|file| match &file.load {
                    Some(FileLoad::Text(view)) => Some(view.read(cx).buffer.text().to_string()),
                    _ => None,
                });
            let text = open.unwrap_or_else(|| {
                std::fs::read_to_string(std::path::Path::new(&tabs.root).join(&problem.path))
                    .unwrap_or_default()
            });
            texts.insert(problem.path.clone(), text);
        }
        let english = crate::screens::file_view::english(cx);
        super::problems_view::problems_prompt(problems, &texts, english)
    }

    /// ⌘⇧M, or the strip's counts.
    pub(crate) fn toggle_problems(&mut self, cx: &mut Context<Self>) {
        let front = self.files.as_ref().and_then(|tabs| tabs.lists.front);
        if front == Some(ListKind::Problems) {
            if let Some(tabs) = self.files.as_mut() {
                tabs.lists.front = None;
                self.focus_editor = true;
                cx.notify();
            }
        } else {
            self.show_problems(cx);
        }
    }

    /// The list in front, for the strip to keep in view.
    pub(crate) fn list_front(&self) -> Option<(usize, SharedString)> {
        let tabs = self.files.as_ref()?;
        let kind = tabs.lists.front?;
        let key = match kind {
            ListKind::References => "\u{0}references",
            ListKind::Problems => "\u{0}problems",
        };
        Some((1 + tabs.files.len() + tabs.lists.position(kind), key.into()))
    }
}

/// The list in front takes the keyboard once it shows.
pub(super) fn take_focus(stage: &mut Stage, window: &mut Window, cx: &mut Context<Stage>) {
    let Some(tabs) = stage.files.as_mut() else {
        return;
    };
    if !tabs.lists.focus || stage.chat_active {
        return;
    }
    tabs.lists.focus = false;
    if let Some(focus) = tabs.lists.front_focus(cx) {
        window.focus(&focus, cx);
    }
}

pub(super) fn list_body(stage: &Stage) -> Option<AnyElement> {
    let lists = &stage.files.as_ref()?.lists;
    Some(match lists.front? {
        ListKind::References => lists.references.clone()?.into_any_element(),
        ListKind::Problems => lists.problems.clone()?.into_any_element(),
    })
}

/// The lists' tabs, after the files'.
pub(super) fn list_tabs(stage: &Stage, cx: &mut Context<Stage>) -> Vec<AnyElement> {
    let Some(tabs) = stage.files.as_ref() else {
        return Vec::new();
    };
    let front = (!stage.chat_active).then_some(tabs.lists.front).flatten();
    let mut out = Vec::new();
    if let Some(view) = &tabs.lists.references {
        let label = cx.t_with(
            "codeList.referencesTab",
            &Args::default().with("symbol", view.read(cx).symbol.clone()),
        );
        out.push(list_tab(
            ListKind::References,
            "text-search",
            label,
            front == Some(ListKind::References),
            cx,
        ));
    }
    if tabs.lists.problems.is_some() {
        let label = cx.t("codeList.problemsTab");
        out.push(list_tab(
            ListKind::Problems,
            "triangle-alert",
            label,
            front == Some(ListKind::Problems),
            cx,
        ));
    }
    out
}

fn list_tab(
    kind: ListKind,
    icon: &'static str,
    label: SharedString,
    active: bool,
    cx: &mut Context<Stage>,
) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let foreground = colors.foreground;
    let id = match kind {
        ListKind::References => "stage-references-tab",
        ListKind::Problems => "stage-problems-tab",
    };
    let group = SharedString::from(id);
    super::view::tab_base(id, active, cx)
        .group(group.clone())
        .max_w(px(240.0))
        .px(px(8.0))
        .on_click(cx.listener(move |stage, _, _, cx| stage.bring_list(kind, cx)))
        .child(Icon::new(icon).size(13.0).stroke(1.8))
        .child(div().min_w_0().truncate().child(label))
        .child(
            div()
                .id(SharedString::from(format!("{id}-close")))
                .debug_selector(move || format!("{id}-close"))
                .flex_shrink_0()
                .rounded(px(4.0))
                .p(px(2.0))
                .text_color(colors.muted_foreground)
                .invisible()
                .group_hover(group, |style| style.visible())
                .hover(move |style| style.text_color(foreground))
                .on_click(cx.listener(move |stage, _, _, cx| {
                    cx.stop_propagation();
                    stage.close_list(kind, cx)
                }))
                .child(Icon::new("x").size(12.0).stroke(2.0)),
        )
        .into_any_element()
}

/// A small key, as the lists' header shows them.
pub(super) fn kbd(key: &'static str, cx: &gpui::App) -> AnyElement {
    let colors = cx.theme().colors.clone();
    div()
        .px(px(5.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(colors.border)
        // The UI font: the mono one has no "↵".
        .text_size(px(10.5))
        .text_color(colors.muted_foreground)
        .child(key)
        .into_any_element()
}

/// A file's row over its places: icon, name, folder, how many.
pub(super) fn file_row(path: &str, count: usize, cx: &gpui::App) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let (folder, name) = match path.rsplit_once('/') {
        Some((folder, name)) => (format!("{folder}/"), name.to_string()),
        None => (String::new(), path.to_string()),
    };
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .h(px(26.0))
        .px(px(16.0))
        .mt(px(4.0))
        .text_size(px(12.0))
        .child(
            gpui::img(crate::project::file_icon::file_icon(&name))
                .size(px(14.0))
                .flex_shrink_0(),
        )
        .child(div().font_weight(gpui::FontWeight::MEDIUM).child(name))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(colors.muted_foreground)
                .child(folder),
        )
        .child(div().flex_1())
        .child(
            div()
                .text_size(px(11.0))
                .text_color(colors.muted_foreground)
                .child(count.to_string()),
        )
        .into_any_element()
}

/// A row index kept inside `0..len` after a step.
pub(super) fn step(selected: usize, len: usize, forward: bool) -> usize {
    if len == 0 {
        return 0;
    }
    if forward {
        (selected + 1).min(len - 1)
    } else {
        selected.saturating_sub(1)
    }
}
