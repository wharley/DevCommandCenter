//! Getting files into the prompt: the + menu's picker, a pasted image (saved
//! as `dcc_img_<uuid>` in the attachments' folder), a drop, and the
//! `@arquivo` popup. Paths inside the task's checkout go in relative.

use crate::data::task_git;
use crate::data::task_place::TaskPlace;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use gpui::{AppContext, ClipboardEntry, Context, ImageFormat, PathPromptOptions, Window};

use super::Composer;
use super::mentions::{self, FileList, MentionMenu, MenuItem};
use super::prompt::relative_to_workspace;
use super::slash;
use crate::data::prompt::is_image_path;
use crate::data::team::{self, Team};
use crate::i18n::Translate;
use crate::ui::Toaster;
use crate::ui::text_area::Chip;

fn extension(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Gif => "gif",
        ImageFormat::Webp => "webp",
        ImageFormat::Svg => "svg",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Tiff => "tiff",
        _ => "png",
    }
}

impl Composer {
    pub(super) fn chip_for(&self, path: &std::path::Path) -> Chip {
        let stored = relative_to_workspace(self.session.workspace_path.as_deref(), path);
        if is_image_path(&stored) {
            Chip::Image(stored)
        } else {
            Chip::File(stored)
        }
    }

    /// Files picked or dropped go in at the caret, in order.
    pub(crate) fn add_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if !self.session.usable() || paths.is_empty() {
            return;
        }
        // An image whose path has a space goes as a copy without it, so the
        // provider attaches it (`image_for_prompt`); what is in the temp
        // folder goes as a copy that stays.
        let chips: Vec<Chip> = paths
            .iter()
            .map(|path| {
                if is_image_path(&path.to_string_lossy()) {
                    self.chip_for(&dcc_infra::prompt_attachments::image_for_prompt(path))
                } else {
                    self.chip_for(&dcc_infra::prompt_attachments::file_for_prompt(path))
                }
            })
            .collect();
        self.input.update(cx, |input, cx| {
            for chip in chips {
                input.insert_chip(chip, None, cx);
            }
        });
    }

    /// "Capturar janela de aplicativo" (the + menu): the chosen windows
    /// come in as images, in the order picked.
    pub(crate) fn open_appshots(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let source = super::appshots::Source::system();
        let floating = self.quick || self.float;
        let dialog = cx.new(|cx| {
            let mut dialog = super::appshots::AppshotsDialog::new(source, window, cx);
            dialog.dimmed = !floating;
            dialog
        });
        let events = cx.subscribe(&dialog, |composer, _, event, cx| {
            if let super::appshots::AppshotsEvent::Attach(paths) = event {
                composer.add_paths(paths.clone(), cx);
            }
            composer.appshots = None;
            cx.notify();
        });
        self.appshots = Some((dialog, events));
        cx.notify();
    }

    /// "Adicionar anexo": the system's file picker, several at once.
    pub(crate) fn open_picker(&mut self, cx: &mut Context<Self>) {
        let prompt = cx.t("composer.attachments.pickerTitle");
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(prompt),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.add_paths(paths, cx));
        })
        .detach();
    }

    /// An image on the clipboard: saved, then a chip at
    /// the end of the prompt.
    pub(crate) fn paste_image(&mut self, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        let images: Vec<(Vec<u8>, &'static str)> = item
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                ClipboardEntry::Image(image) => {
                    Some((image.bytes.clone(), extension(image.format)))
                }
                _ => None,
            })
            .collect();
        if images.is_empty() || !self.session.usable() {
            return;
        }
        let failure = cx.t("composer.attachments.error");
        cx.spawn(async move |this, cx| {
            let saved = cx
                .background_executor()
                .spawn(async move {
                    images
                        .into_iter()
                        .map(|(bytes, ext)| dcc_infra::prompt_attachments::save_image(&bytes, ext))
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                for result in saved {
                    match result {
                        Ok(path) => {
                            let chip = this.chip_for(&path);
                            this.input
                                .update(cx, |input, cx| input.insert_chip(chip, None, cx));
                        }
                        Err(error) => Toaster::error_with(failure.clone(), error.to_string(), cx),
                    }
                }
            });
        })
        .detach();
    }

    /// Each `@Nome` of the team in the agent's color; the text stays as
    /// typed, which is what the task's agent reads.
    fn tint_agents(&mut self, cx: &mut Context<Self>) {
        let tints = team::names(&Team::members(cx)).find(self.input.read(cx).text());
        self.input.update(cx, |input, _| input.set_tints(tints));
    }

    /// Opens, filters or closes the popup for the `@query` before the caret.
    pub(crate) fn update_mention(&mut self, cx: &mut Context<Self>) {
        self.tint_agents(cx);
        let (before, has_selection) = {
            let input = self.input.read(cx);
            (
                input.text()[..input.cursor()].to_string(),
                input.has_selection(),
            )
        };
        self.highlight_typed_command(cx);
        if !has_selection && let Some((range, query)) = slash::trigger(&before) {
            let idle = self.session.session_id.is_some() && !self.session.running;
            let commands = slash::filter(
                &slash::available(self.provider(), idle, self.side_questions_offered()),
                &query,
            );
            let options = commands.into_iter().map(MenuItem::Command).collect();
            return self.open_menu(range, options, cx);
        }
        let Some((range, query)) = (!has_selection)
            .then(|| mentions::trigger(&before))
            .flatten()
        else {
            return self.close_mention(cx);
        };
        let mut options: Vec<MenuItem> = team::matching(&Team::members(cx), &query)
            .into_iter()
            .map(MenuItem::Agent)
            .collect();
        let Some(root) = self.session.workspace_path.clone() else {
            return self.open_menu(range, options, cx);
        };
        let files = match &self.files {
            Some(list) if list.root == root => list.files.clone(),
            _ => Arc::new(Vec::new()),
        };
        if !self
            .files
            .as_ref()
            .is_some_and(|list| list.fresh_for(&root))
        {
            self.load_files(root, cx);
        }
        options.extend(
            mentions::filter(&files, &query)
                .into_iter()
                .map(MenuItem::File),
        );
        self.open_menu(range, options, cx);
    }

    fn open_menu(
        &mut self,
        range: std::ops::Range<usize>,
        options: Vec<MenuItem>,
        cx: &mut Context<Self>,
    ) {
        if options.is_empty() {
            return self.close_mention(cx);
        }
        let selected = self
            .mention
            .as_ref()
            .filter(|menu| menu.range.start == range.start)
            .map_or(0, |menu| menu.selected.min(options.len() - 1));
        self.mention = Some(MentionMenu {
            range,
            options,
            selected,
        });
        self.input.update(cx, |input, _| input.set_menu_open(true));
        cx.notify();
    }

    fn load_files(&mut self, root: String, cx: &mut Context<Self>) {
        if self.files_loading {
            return;
        }
        self.files_loading = true;
        // Listed where the task lives, this Mac or its machine.
        let place = TaskPlace::of(&root, self.session.task_id.as_deref());
        cx.spawn(async move |this, cx| {
            let files = cx
                .background_executor()
                .spawn(async move {
                    place
                        .and_then(|place| task_git::tracked_files(&place).ok())
                        .unwrap_or_default()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.files_loading = false;
                this.files = Some(FileList {
                    root,
                    files: Arc::new(files),
                    read_at: Instant::now(),
                });
                this.update_mention(cx);
            });
        })
        .detach();
    }

    pub(crate) fn close_mention(&mut self, cx: &mut Context<Self>) {
        if self.mention.take().is_some() {
            self.input.update(cx, |input, _| input.set_menu_open(false));
            cx.notify();
        }
    }

    pub(crate) fn move_mention(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(menu) = self.mention.as_mut() {
            menu.move_by(delta);
            cx.notify();
        }
    }

    pub(crate) fn highlight_mention(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(menu) = self.mention.as_mut()
            && menu.selected != index
            && index < menu.options.len()
        {
            menu.selected = index;
            cx.notify();
        }
    }

    /// A file replaces the typed `@query` with a chip and a space; a command
    /// runs (`clientActionHandlers`) or goes in for the person to finish.
    pub(crate) fn accept_mention(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let Some(menu) = self.mention.take() else {
            return;
        };
        let Some(item) = menu.options.get(index.unwrap_or(menu.selected)).cloned() else {
            return;
        };
        self.input.update(cx, |input, _| input.set_menu_open(false));
        match item {
            MenuItem::Agent(id) => {
                let members = Team::members(cx);
                if let Some(member) = members.iter().find(|member| member.id == id) {
                    let name = format!("@{} ", member.name);
                    self.input.update(cx, |input, cx| {
                        input.replace_range(menu.range.clone(), &name, cx)
                    });
                }
            }
            MenuItem::File(path) => self.input.update(cx, |input, cx| {
                input.insert_chip(Chip::File(path), Some(menu.range.clone()), cx);
                input.insert(" ", cx);
            }),
            MenuItem::Command(slash::Command::Clear) => {
                self.input.update(cx, |input, cx| input.set_text("", cx));
            }
            MenuItem::Command(slash::Command::Compact) => {
                self.input.update(cx, |input, cx| input.set_text("", cx));
                self.send_text("/compact", cx);
            }
            MenuItem::Command(command) => self.input.update(cx, |input, cx| {
                input.replace_range(menu.range.clone(), &format!("/{} ", command.name()), cx)
            }),
        }
        cx.notify();
    }

    /// Paints a leading command the provider runs (`/goal …`) as recognized.
    fn highlight_typed_command(&mut self, cx: &mut Context<Self>) {
        let names: Vec<&'static str> =
            slash::available(self.provider(), true, self.side_questions_offered())
                .into_iter()
                .filter(|command| command.runs_when_typed())
                .map(slash::Command::name)
                .collect();
        let range = slash::leading(self.input.read(cx).text(), &names);
        self.input
            .update(cx, |input, _| input.set_command_range(range));
    }
}
