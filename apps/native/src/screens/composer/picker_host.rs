//! Who the model picker (`picker`) picks for. The task's composer and an
//! agent (its editor, and the Coordinator's conversation head, as Synara
//! draws its mate's model in the thread's strip with the chat's own
//! picker) each say what is chosen and keep a pick their own way; the
//! picker's look and its keys are one.

use dcc_core::domain::provider::ProviderDescriptor;
use gpui::{AnyElement, Context, Focusable, KeyDownEvent, Pixels, SharedString, Window};

use super::picker::PickerState;
use crate::data::composer_settings::{DEFAULT_EFFORT, EffortChoice, clamp_effort};
use crate::data::model_picker::{self, MAX_SHORTCUT_ROWS, ModelFavorite, PickerRow, is_favorited};

pub(crate) trait ModelPickerHost: Sized + 'static {
    fn picker(&self) -> &PickerState;
    fn picker_mut(&mut self) -> &mut PickerState;
    /// The providers and their models; none while they are read.
    fn picker_catalog(&self) -> Option<&[ProviderDescriptor]>;
    fn picker_provider(&self) -> Option<String>;
    fn picker_model(&self) -> Option<String>;
    fn picker_effort(&self) -> EffortChoice;
    /// A provider (its first model) or a model picked.
    fn picker_select(&mut self, provider: String, model: Option<String>, cx: &mut Context<Self>);
    fn picker_set_effort(&mut self, choice: EffortChoice, cx: &mut Context<Self>);
    /// The ⭐ models, the composer's and every agent's alike.
    fn picker_favorites(&self) -> Vec<ModelFavorite>;
    fn picker_set_favorites(&mut self, favorites: Vec<ModelFavorite>, cx: &mut Context<Self>);

    /// "Resposta direta", the composer's alone.
    fn picker_fast(&self) -> Option<bool> {
        None
    }
    fn picker_set_fast(&mut self, _fast: bool, _cx: &mut Context<Self>) {}
    /// Whether the last step is "ultrathink" (a word the composer puts in
    /// the prompt; an agent's effort goes to the provider as is).
    fn picker_ultrathink(&self) -> bool {
        true
    }
    /// Whether the picker may open now.
    fn picker_enabled(&self) -> bool {
        true
    }
    /// The picker just opened: what it shows may be read again.
    fn picker_opened(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}
    /// The picker just closed.
    fn picker_closed(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}
    /// Which account the tab shown runs as, under the tabs.
    fn picker_accounts(&self, _cx: &mut Context<Self>) -> Option<AnyElement> {
        None
    }
    /// How much of the plan is left, at the bottom.
    fn picker_usage(&self, _cx: &mut Context<Self>) -> Option<AnyElement> {
        None
    }
    /// The line under the list for `count` providers that are not ready,
    /// when the host says it its own way (a machine's).
    fn picker_hidden_line(&self, _count: usize) -> Option<SharedString> {
        None
    }

    /// The selected model's effort steps (`DEFAULT_EFFORT_LEVELS` when it
    /// is not listed).
    fn picker_effort_levels(&self) -> Vec<String> {
        let provider = self.picker_provider();
        let model = self.picker_model();
        self.picker_catalog()
            .and_then(|catalog| {
                catalog
                    .iter()
                    .find(|entry| Some(&entry.id.0) == provider.as_ref())
            })
            .and_then(|entry| {
                entry
                    .models
                    .iter()
                    .find(|entry| Some(&entry.id) == model.as_ref())
            })
            .map(|model| model.effort_levels.clone())
            .unwrap_or_else(|| {
                crate::data::composer_settings::DEFAULT_EFFORT_LEVELS
                    .iter()
                    .map(|level| level.to_string())
                    .collect()
            })
    }

    /// The effort's stops on the slider.
    fn picker_effort_steps(&self) -> Vec<String> {
        let ultrathink = self.picker_ultrathink();
        model_picker::effort_steps(&self.picker_effort_levels())
            .into_iter()
            .filter(|step| ultrathink || step != "ultrathink")
            .collect()
    }

    /// The effort shown (`ultrathink` when picked).
    fn picker_effort_label(&self) -> String {
        let choice = self.picker_effort();
        if choice.ultrathink {
            "ultrathink".into()
        } else {
            clamp_effort(&choice.effort, &self.picker_effort_levels())
        }
    }

    fn picker_query(&self, cx: &gpui::App) -> String {
        self.picker().search.read(cx).text().to_string()
    }

    fn picker_rows(&self, cx: &gpui::App) -> Vec<PickerRow> {
        let Some(catalog) = self.picker_catalog() else {
            return Vec::new();
        };
        model_picker::rows(
            catalog,
            &self.picker_favorites(),
            &self.picker().tab,
            &self.picker_query(cx),
            self.picker_provider().as_deref(),
        )
    }

    fn set_picker_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if open == self.picker().open || (open && !self.picker_enabled()) {
            return;
        }
        self.picker_mut().open = open;
        if open {
            self.picker_mut().before = window.focused(cx);
            self.picker_opened(window, cx);
            if let Some(catalog) = self.picker_catalog() {
                let tab = model_picker::initial_tab(
                    catalog,
                    &self.picker_favorites(),
                    self.picker_provider().as_deref(),
                );
                self.picker_mut().tab = tab;
            }
            self.picker_mut().highlighted = 0;
            let search = self.picker().search.clone();
            search.update(cx, |search, cx| search.set_text("", cx));
            let handle = search.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        } else {
            // Back to what had it: the dialog around the picker keeps
            // hearing its keys.
            let search = self.picker().search.read(cx).focus_handle(cx);
            let before = self.picker_mut().before.take();
            if let Some(before) = before.filter(|_| search.is_focused(window)) {
                window.focus(&before, cx);
            }
            self.picker_closed(window, cx);
        }
        cx.notify();
    }

    fn set_picker_tab(&mut self, tab: String, window: &mut Window, cx: &mut Context<Self>) {
        self.picker_mut().tab = tab;
        self.picker_mut().highlighted = 0;
        let handle = self.picker().search.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    /// A row picked: its provider and model, a favorite's effort too.
    fn pick_row(&mut self, row: PickerRow, window: &mut Window, cx: &mut Context<Self>) {
        self.picker_select(row.provider_id.clone(), Some(row.model_id.clone()), cx);
        if let Some(favorite) = &row.favorite {
            let choice = match favorite.effort.as_deref() {
                Some("ultrathink") => EffortChoice {
                    effort: self.picker_effort().effort,
                    ultrathink: true,
                },
                effort => EffortChoice {
                    effort: effort.unwrap_or(DEFAULT_EFFORT).to_string(),
                    ultrathink: false,
                },
            };
            self.picker_set_effort(choice, cx);
        }
        self.set_picker_open(false, window, cx);
    }

    /// ⭐ on a row: off when starred; else saved with the effort in use.
    fn toggle_favorite(&mut self, row: &PickerRow, cx: &mut Context<Self>) {
        let mut favorites = self.picker_favorites();
        if let Some(favorite) = &row.favorite {
            favorites.retain(|entry| entry != favorite);
        } else if is_favorited(&favorites, &row.provider_id, &row.model_id) {
            favorites.retain(|entry| {
                entry.provider_id != row.provider_id || entry.model_id != row.model_id
            });
        } else {
            let levels = self
                .picker_catalog()
                .and_then(|catalog| catalog.iter().find(|entry| entry.id.0 == row.provider_id))
                .and_then(|provider| {
                    provider
                        .models
                        .iter()
                        .find(|model| model.id == row.model_id)
                })
                .map(|model| model.effort_levels.clone())
                .unwrap_or_default();
            let choice = self.picker_effort();
            let effort = (!levels.is_empty()).then(|| {
                if choice.ultrathink {
                    "ultrathink".to_string()
                } else {
                    clamp_effort(&choice.effort, &levels)
                }
            });
            favorites.push(ModelFavorite {
                provider_id: row.provider_id.clone(),
                model_id: row.model_id.clone(),
                effort,
            });
        }
        self.picker_set_favorites(model_picker::clean_favorites(favorites), cx);
    }

    /// ⌘1…⌘9 picks a visible row; ↑ ↓ move the highlight.
    fn picker_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let rows = self.picker_rows(cx);
        if keystroke.modifiers.platform
            && !keystroke.modifiers.alt
            && !keystroke.modifiers.shift
            && let Ok(digit) = keystroke.key.parse::<usize>()
            && (1..=MAX_SHORTCUT_ROWS).contains(&digit)
        {
            if let Some(row) = rows.get(digit - 1).cloned() {
                cx.stop_propagation();
                self.pick_row(row, window, cx);
            }
            return;
        }
        let highlighted = self.picker().highlighted;
        let next = match keystroke.key.as_str() {
            "down" => (highlighted + 1).min(rows.len().saturating_sub(1)),
            "up" => highlighted.saturating_sub(1),
            _ => return,
        };
        self.picker_mut().highlighted = next;
        cx.stop_propagation();
        cx.notify();
    }

    /// The slider's stop under the pointer.
    fn slider_step(&self, x: Pixels, steps: usize) -> Option<usize> {
        let bounds = self.picker().slider.get()?;
        let width = f32::from(bounds.size.width);
        if width <= 36.0 || steps < 2 {
            return Some(0);
        }
        let ratio = ((f32::from(x - bounds.left()) - 18.0) / (width - 36.0)).clamp(0.0, 1.0);
        Some((ratio * (steps - 1) as f32).round() as usize)
    }

    fn commit_step(&mut self, step: &str, cx: &mut Context<Self>) {
        let choice = if step == "ultrathink" {
            EffortChoice {
                effort: self.picker_effort().effort,
                ultrathink: true,
            }
        } else {
            EffortChoice {
                effort: step.to_string(),
                ultrathink: false,
            }
        };
        if choice != self.picker_effort() {
            self.picker_set_effort(choice, cx);
        }
    }
}
