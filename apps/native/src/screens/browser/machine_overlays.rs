//! What the panel draws over a machine page's picture, where the machine's
//! browser draws nothing anyone sees: a `<select>`'s options (the chosen
//! one goes back), the sheet of a file field (the file goes from this Mac
//! to the page) and the strip of a download (it comes from the machine to
//! this Mac on a click).

use std::path::PathBuf;

use gpui::{
    AnyElement, Context, FontWeight, MouseButton, MouseDownEvent, PathPromptOptions, div,
    prelude::*, px,
};
use serde_json::{Value, json};

use super::surface::BrowserSurface;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, Toaster, card_shadow};

/// The most of a request's files the machine's channel takes
/// (`machine_browser_host::files::MAX_BYTES`).
const MAX_FILES_MB: u64 = 10;

/// A `<select>` the person pressed: its options and where it is on the page.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectList {
    /// Label, disabled, the option's index.
    pub options: Vec<(String, bool, u32)>,
    pub selected: i64,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl SelectList {
    pub fn read(value: &Value) -> Option<Self> {
        let options: Vec<(String, bool, u32)> = value["options"]
            .as_array()?
            .iter()
            .filter_map(|option| {
                Some((
                    option["label"].as_str()?.to_string(),
                    option["disabled"].as_bool().unwrap_or(false),
                    option["index"].as_u64()? as u32,
                ))
            })
            .collect();
        (!options.is_empty()).then(|| Self {
            options,
            selected: value["selected"].as_i64().unwrap_or(-1),
            x: value["x"].as_f64().unwrap_or(0.0) as f32,
            y: value["y"].as_f64().unwrap_or(0.0) as f32,
            width: value["width"].as_f64().unwrap_or(0.0) as f32,
            height: value["height"].as_f64().unwrap_or(0.0) as f32,
        })
    }
}

/// A file field that asked for files.
pub struct Chooser {
    pub id: i64,
    pub multiple: bool,
    pub sending: bool,
}

/// A download of the page, on the machine.
pub struct Offer {
    pub id: String,
    pub name: String,
    /// Finished there: it can come to this Mac.
    pub done: bool,
    pub saving: bool,
}

impl BrowserSurface {
    fn choose_option(&mut self, index: u32, cx: &mut Context<Self>) {
        let Some(state) = self.machine.as_mut() else {
            return;
        };
        state.select = None;
        state
            .page
            .act(vec![json!({ "type": "choose", "index": index })], None);
        cx.notify();
    }

    /// The options under the field, the chosen one marked.
    pub(super) fn select_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let list = self.machine.as_ref()?.select.clone()?;
        let colors = cx.theme().colors.clone();
        let items = list.options.iter().map(|(label, disabled, index)| {
            let (index, disabled) = (*index, *disabled);
            let chosen = i64::from(index) == list.selected;
            div()
                .id(("browser-machine-option", index as usize))
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(5.0))
                .when(chosen, |item| item.bg(colors.accent))
                .when(disabled, |item| item.text_color(colors.muted_foreground))
                .when(!disabled, |item| {
                    item.cursor_pointer()
                        .hover(|item| item.bg(colors.accent))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |surface, _: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                surface.choose_option(index, cx);
                            }),
                        )
                })
                .child(
                    div()
                        .w(px(12.0))
                        .flex_shrink_0()
                        .when(chosen, |slot| slot.child(Icon::new("check").size(12.0))),
                )
                .child(div().truncate().child(label.clone()))
        });
        Some(
            div()
                .id("browser-machine-select")
                .debug_selector(|| "browser-machine-select".into())
                .absolute()
                .left(px(list.x))
                .top(px(list.y + list.height + 2.0))
                .w(px(list.width.max(160.0)))
                .max_h(px(280.0))
                .overflow_y_scroll()
                .p(px(4.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(colors.border)
                .bg(colors.popover)
                .text_color(colors.popover_foreground)
                .text_size(px(12.5))
                .shadow(card_shadow())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .children(items)
                .into_any_element(),
        )
    }

    /// "A página pediu um arquivo", at the top of the page.
    pub(super) fn file_sheet(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let chooser = self.machine.as_ref()?.chooser.as_ref()?;
        let colors = cx.theme().colors.clone();
        let sending = chooser.sending;
        let cancel = Button::new("browser-machine-file-cancel")
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .disabled(sending)
            .on_click(cx.listener(|surface, _, _, cx| {
                if let Some(state) = surface.machine.as_mut() {
                    state.chooser = None;
                }
                cx.notify();
            }))
            .child(cx.t("browser.machine.fileCancel"));
        let choose = Button::new("browser-machine-file-choose")
            .variant(ButtonVariant::Default)
            .size(ButtonSize::Sm)
            .disabled(sending)
            .on_click(cx.listener(|surface, _, _, cx| surface.choose_files(cx)))
            .child(if sending {
                cx.t("browser.machine.fileSending")
            } else {
                cx.t("browser.machine.fileChoose")
            });
        Some(
            div()
                .id("browser-machine-file")
                .debug_selector(|| "browser-machine-file".into())
                .absolute()
                .top(px(8.0))
                .left(px(8.0))
                .right(px(8.0))
                .px(px(12.0))
                .py(px(11.0))
                .rounded(px(10.0))
                .border_1()
                .border_color(colors.border)
                .bg(colors.card)
                .text_color(colors.card_foreground)
                .text_size(px(12.5))
                .shadow(card_shadow())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(cx.t("browser.machine.fileTitle")),
                )
                .child(
                    div()
                        .mt(px(2.0))
                        .mb(px(9.0))
                        .text_size(px(12.0))
                        .text_color(colors.muted_foreground)
                        .child(cx.t("browser.machine.fileHint")),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(7.0))
                        .child(cancel)
                        .child(choose),
                )
                .into_any_element(),
        )
    }

    /// This Mac's file picker; what is picked goes to the page.
    fn choose_files(&mut self, cx: &mut Context<Self>) {
        let Some(chooser) = self
            .machine
            .as_ref()
            .and_then(|state| state.chooser.as_ref())
        else {
            return;
        };
        let (chooser_id, multiple) = (chooser.id, chooser.multiple);
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple,
            prompt: None,
        });
        let too_large = cx.t_with(
            "browser.machine.fileTooLarge",
            &Args::default().with("size", MAX_FILES_MB.to_string()),
        );
        let failed = cx.t("browser.machine.fileFailed");
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let read = cx
                .background_executor()
                .spawn(async move { read_files(&paths) })
                .await;
            let Some(files) = read else {
                let _ = cx.update(|cx| Toaster::error(too_large, cx));
                return;
            };
            let scope = this
                .update(cx, |surface, cx| {
                    let state = surface.machine.as_mut()?;
                    state.chooser.as_mut()?.sending = true;
                    cx.notify();
                    Some(state.page.scope.clone())
                })
                .ok()
                .flatten();
            let Some(scope) = scope else {
                return;
            };
            let sent = cx
                .background_executor()
                .spawn(async move { scope.send_files(chooser_id, &files) })
                .await;
            let _ = this.update(cx, |surface, cx| {
                if let Some(state) = surface.machine.as_mut() {
                    state.chooser = None;
                }
                if let Err(error) = sent {
                    Toaster::error_with(failed, error.to_string(), cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// "Salvar no Mac": the file comes from the machine, saved where the
    /// person picks, with the page's name for it.
    pub(super) fn save_download(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.machine.as_mut() else {
            return;
        };
        let Some(offer) = state
            .download
            .as_mut()
            .filter(|offer| offer.done && !offer.saving)
        else {
            return;
        };
        offer.saving = true;
        let (id, name, scope) = (
            offer.id.clone(),
            offer.name.clone(),
            state.page.scope.clone(),
        );
        let start = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir);
        let answer = cx.prompt_for_new_path(&start, Some(&name));
        let failed = cx.t("browser.machine.saveFailed");
        cx.notify();
        cx.spawn(async move |this, cx| {
            let target = match answer.await {
                Ok(Ok(Some(target))) => Some(target),
                _ => None,
            };
            let saved = match target {
                Some(target) => Some(
                    cx.background_executor()
                        .spawn(async move {
                            let (_, bytes) =
                                scope.download(&id).map_err(|error| error.to_string())?;
                            std::fs::write(&target, bytes).map_err(|error| error.to_string())
                        })
                        .await,
                ),
                None => None,
            };
            let _ = this.update(cx, |surface, cx| {
                if let Some(state) = surface.machine.as_mut() {
                    match &saved {
                        Some(Ok(())) => state.download = None,
                        _ => {
                            if let Some(offer) = state.download.as_mut() {
                                offer.saving = false;
                            }
                        }
                    }
                }
                if let Some(Err(error)) = saved {
                    Toaster::error_with(failed, error, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// "⤓ pedidos.csv baixado na VPS · Salvar no Mac".
    pub(super) fn download_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let offer = self.machine.as_ref()?.download.as_ref()?;
        let colors = cx.theme().colors.clone();
        let name = Args::default().with("name", offer.name.clone());
        let text = if offer.done {
            cx.t_with("browser.machine.downloaded", &name)
        } else {
            cx.t_with("browser.machine.downloading", &name)
        };
        let link = offer.done.then(|| {
            div()
                .id("browser-machine-save")
                .debug_selector(|| "browser-machine-save".into())
                .flex_shrink_0()
                .cursor_pointer()
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.info)
                .child(if offer.saving {
                    cx.t("browser.machine.saving")
                } else {
                    cx.t("browser.machine.saveOnMac")
                })
                .on_click(cx.listener(|surface, _, _, cx| surface.save_download(cx)))
        });
        Some(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(colors.foreground)
                        .child(Icon::new("download").size(12.0)),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(colors.foreground)
                        .child(text),
                )
                .children(link)
                .into_any_element(),
        )
    }
}

/// The picked files, each with its name; none over the channel's limit.
fn read_files(paths: &[PathBuf]) -> Option<Vec<(String, Vec<u8>)>> {
    let mut total = 0u64;
    let mut files = Vec::new();
    for path in paths {
        total += std::fs::metadata(path).ok()?.len();
        if total > MAX_FILES_MB * 1024 * 1024 {
            return None;
        }
        let name = path.file_name()?.to_string_lossy().to_string();
        files.push((name, std::fs::read(path).ok()?));
    }
    Some(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_selects_options_read_with_where_it_is() {
        let list = SelectList::read(&json!({
            "options": [
                { "label": "Retirar", "disabled": false, "index": 0 },
                { "label": "Jamef", "disabled": true, "index": 2 },
            ],
            "selected": 0, "x": 10.0, "y": 20.0, "width": 190.0, "height": 28.0,
        }))
        .unwrap();
        assert_eq!(list.options[1], ("Jamef".into(), true, 2));
        assert_eq!((list.x, list.y, list.height), (10.0, 20.0, 28.0));
        assert!(SelectList::read(&json!({ "options": [] })).is_none());
        assert!(SelectList::read(&Value::Null).is_none());
    }

    #[test]
    fn files_over_the_channels_limit_are_not_read() {
        let folder = tempfile::tempdir().unwrap();
        let small = folder.path().join("a.json");
        std::fs::write(&small, b"{}").unwrap();
        assert_eq!(
            read_files(std::slice::from_ref(&small)),
            Some(vec![("a.json".into(), b"{}".to_vec())])
        );
        let large = folder.path().join("b.bin");
        std::fs::File::create(&large)
            .unwrap()
            .set_len(MAX_FILES_MB * 1024 * 1024 + 1)
            .unwrap();
        assert_eq!(read_files(&[small, large]), None);
    }
}
