//! "Linguagens" (B6): each language's server, where it comes from, how
//! many checkouts it runs in and how much memory it takes, with "Parar",
//! "Ativar"/"Atualizar" (TypeScript and Python into `~/.dcc/lsp`) and the
//! command for the ones a toolchain installs (Rust, Go).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use dcc_infra::lsp::{Language, ServerCommand};
use gpui::{
    AnyElement, ClipboardItem, Context, FontWeight, Image, SharedString, Subscription, Task, div,
    img, prelude::*, px,
};

use super::Settings;
use crate::data::lsp::{Install, ServerState};
use crate::i18n::{Args, Translate};
use crate::project::file_icon::file_icon;
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::{Badge, BadgeVariant, Button, ButtonSize, ButtonVariant};

/// What was found on this machine, per language.
#[derive(Clone, Debug, Default)]
pub(super) struct Found {
    pub server: Option<ServerCommand>,
    /// What DCC installed in `~/.dcc/lsp`, if it did.
    pub ours: Option<String>,
}

#[derive(Default)]
pub(super) struct Languages {
    pub found: HashMap<Language, Found>,
    /// Bytes by process id.
    pub memory: HashMap<u32, u64>,
    pub loaded: bool,
    installing: HashSet<Language>,
    _task: Option<Task<()>>,
    _observe: Option<Subscription>,
}

/// A file of the language, to show the icon the file tree gives it.
fn sample_file(language: Language) -> &'static str {
    match language {
        Language::TypeScript => "index.ts",
        Language::Rust => "main.rs",
        Language::Python => "main.py",
        Language::Go => "main.go",
    }
}

fn icon_of(language: Language) -> Arc<Image> {
    file_icon(sample_file(language))
}

fn megabytes(bytes: u64) -> String {
    format!("{} MB", (bytes + 512 * 1024) / (1024 * 1024))
}

impl Settings {
    /// Looks again at what is installed, and the running servers' memory.
    pub(super) fn ensure_languages(&mut self, cx: &mut Context<Self>) {
        let hub = crate::data::lsp::hub(cx);
        if self.languages._observe.is_none() {
            self.languages._observe = Some(cx.observe(&hub, |settings, hub, cx| {
                // An install ended: what is installed changed.
                let running: HashSet<Language> = Language::ALL
                    .into_iter()
                    .filter(|l| hub.read(cx).install_state(*l) == Some(&Install::Running))
                    .collect();
                let ended = settings
                    .languages
                    .installing
                    .difference(&running)
                    .next()
                    .is_some();
                settings.languages.installing = running;
                if ended {
                    settings.refresh_languages(cx);
                }
                cx.notify();
            }));
        }
        self.refresh_languages(cx);
    }

    fn refresh_languages(&mut self, cx: &mut Context<Self>) {
        let root = self
            .workspace
            .1
            .clone()
            .filter(|root| !root.trim().is_empty())
            .or_else(|| std::env::var("HOME").ok())
            .unwrap_or_else(|| "/".into());
        let pids: Vec<u32> = crate::data::lsp::hub(cx)
            .read(cx)
            .servers()
            .into_iter()
            .filter_map(|server| server.pid)
            .collect();
        self.languages._task = Some(cx.spawn(async move |settings, cx| {
            let (found, memory) = cx
                .background_executor()
                .spawn(async move {
                    let root = std::path::Path::new(&root);
                    let found: HashMap<Language, Found> = Language::ALL
                        .into_iter()
                        .map(|language| {
                            let found = Found {
                                server: dcc_infra::lsp::find_server(language, root),
                                ours: dcc_infra::lsp::installed_version(language),
                            };
                            (language, found)
                        })
                        .collect();
                    let memory: HashMap<u32, u64> = pids
                        .into_iter()
                        .filter_map(|pid| Some((pid, dcc_infra::lsp::memory_of(pid)?)))
                        .collect();
                    (found, memory)
                })
                .await;
            let _ = settings.update(cx, |settings, cx| {
                settings.languages.found = found;
                settings.languages.memory = memory;
                settings.languages.loaded = true;
                cx.notify();
            });
        }));
    }

    pub(super) fn languages_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let hub = crate::data::lsp::hub(cx);
        let servers = hub.read(cx).servers();
        let rows: Vec<AnyElement> = Language::ALL
            .into_iter()
            .map(|language| {
                let running: Vec<_> = servers
                    .iter()
                    .filter(|s| {
                        s.language == language
                            && matches!(
                                s.state,
                                ServerState::Ready
                                    | ServerState::Starting
                                    | ServerState::Indexing { .. }
                            )
                    })
                    .collect();
                let memory: u64 = running
                    .iter()
                    .filter_map(|s| s.pid.and_then(|pid| self.languages.memory.get(&pid)))
                    .sum();
                let install = hub.read(cx).install_state(language).cloned();
                self.language_row(language, running.len(), memory, install, cx)
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(colors.muted_foreground)
                    .child(cx.t("settings.languages.hint")),
            )
            .children(rows)
            .into_any_element()
    }

    fn language_row(
        &self,
        language: Language,
        running: usize,
        memory: u64,
        install: Option<Install>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let colors = theme.colors.clone();
        let mono = theme.fonts.mono.clone();
        let failed_color = StateTone::Failed.text(theme);
        let ok_color = StateTone::Done.text(theme);
        let icon = icon_of(language);
        let found = self.languages.found.get(&language).cloned();
        let loaded = self.languages.loaded;
        let server = found.as_ref().and_then(|f| f.server.clone());
        let ours = found.as_ref().and_then(|f| f.ours.clone());
        let key = language.key();
        let title = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.foreground)
                    .child(cx.t(&format!("settings.languages.names.{key}"))),
            )
            .children(server.as_ref().map(|server| {
                let version = ours
                    .clone()
                    .filter(|_| dcc_infra::lsp::npm_package(language).is_some())
                    .map(|v| format!(" {v}"))
                    .unwrap_or_default();
                div()
                    .text_color(colors.muted_foreground)
                    .child(format!("· {}{version}", server.name))
            }));
        let path: SharedString = match (&server, loaded) {
            (_, false) => cx.t("settings.languages.looking"),
            (Some(server), true) => server.program.display().to_string().into(),
            (None, true) => match language.install_hint() {
                Some(hint) => cx.t_with(
                    "settings.languages.notFoundHint",
                    &Args::default().with("hint", hint),
                ),
                None => cx.t("settings.languages.notInstalled"),
            },
        };
        let status: AnyElement = if running > 0 {
            // Memory is read in the background; until it is known the
            // badge only says where the server runs, never "0 MB".
            let label = if memory > 0 {
                cx.t_with(
                    "settings.languages.running",
                    &Args::count(running as i64).with("memory", megabytes(memory)),
                )
            } else {
                cx.t_with(
                    "settings.languages.runningPlain",
                    &Args::count(running as i64),
                )
            };
            div()
                .debug_selector(move || format!("settings-language-running-{key}"))
                .text_size(px(11.0))
                .px(px(8.0))
                .py(px(1.0))
                .rounded_full()
                .border_1()
                .border_color(ok_color.opacity(0.4))
                .text_color(ok_color)
                .whitespace_nowrap()
                .child(label)
                .into_any_element()
        } else if server.is_some() {
            Badge::new(cx.t("settings.languages.stopped"), BadgeVariant::Outline).into_any_element()
        } else {
            div().into_any_element()
        };
        let mut actions = div().flex().items_center().gap(px(6.0)).flex_shrink_0();
        if running > 0 {
            actions = actions.child(
                Button::new(SharedString::from(format!("settings-language-stop-{key}")))
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Xs)
                    .child(cx.t("settings.languages.stop"))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        crate::data::lsp::hub(cx)
                            .update(cx, |hub, cx| hub.stop_language(language, cx));
                    })),
            );
        }
        let mut failure = None;
        if dcc_infra::lsp::npm_package(language).is_some() && loaded {
            match install {
                Some(Install::Running) => {
                    actions = actions
                        .child(crate::ui::spinner(
                            SharedString::from(format!("lang-spin-{key}")),
                            11.0,
                        ))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(colors.muted_foreground)
                                .child(cx.t("settings.languages.installing")),
                        );
                }
                other => {
                    if let Some(Install::Failed(error)) = other {
                        failure = Some(error);
                    }
                    // Not installed by anyone: "Ativar"; ours: "Atualizar".
                    let label = if server.is_none() {
                        Some(("settings.languages.activate", ButtonVariant::Default))
                    } else if ours.is_some() {
                        Some(("settings.languages.update", ButtonVariant::Outline))
                    } else {
                        None
                    };
                    if let Some((label, variant)) = label {
                        actions = actions.child(
                            Button::new(SharedString::from(format!(
                                "settings-language-install-{key}"
                            )))
                            .variant(variant)
                            .size(ButtonSize::Xs)
                            .child(cx.t(label))
                            .on_click(cx.listener(
                                move |_, _, _, cx| {
                                    crate::data::lsp::hub(cx)
                                        .update(cx, |hub, cx| hub.install(language, cx));
                                },
                            )),
                        );
                    }
                }
            }
        }
        if server.is_none()
            && loaded
            && let Some(hint) = language.install_hint()
        {
            actions = actions.child(
                Button::new(SharedString::from(format!("settings-language-copy-{key}")))
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Xs)
                    .child(cx.t("settings.languages.copyCommand"))
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(hint.to_string()))
                    }),
            );
        }
        div()
            .debug_selector(move || format!("settings-language-{key}"))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .p(px(14.0))
            .rounded(px(12.0))
            .border_1()
            .border_color(crate::ui::surface_edge(cx.theme()))
            .bg(colors.sidebar.opacity(0.5))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(30.0))
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(colors.border)
                            .bg(colors.background)
                            .child(img(icon).size(px(18.0))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.0))
                            .text_size(px(13.0))
                            .child(title)
                            .child(
                                div()
                                    .font_family(mono)
                                    .text_size(px(11.0))
                                    .text_color(colors.muted_foreground)
                                    .truncate()
                                    .child(path),
                            ),
                    )
                    .child(status)
                    .child(actions),
            )
            .children(failure.map(|error| {
                div()
                    .pl(px(42.0))
                    .text_size(px(11.5))
                    .text_color(failed_color)
                    .child(cx.t_with(
                        "settings.languages.failed",
                        &Args::default().with("error", error.lines().last().unwrap_or_default()),
                    ))
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod icon_tests {
    use super::*;
    use crate::project::file_icon::file_icon_name;

    #[test]
    fn every_language_has_its_own_tree_icon() {
        for (language, icon) in [
            (Language::TypeScript, "typescript"),
            (Language::Rust, "rust"),
            (Language::Python, "python"),
            (Language::Go, "go"),
        ] {
            assert_eq!(file_icon_name(sample_file(language)), icon);
        }
    }
}
