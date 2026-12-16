//! The task's composer as the model picker's host: the pick is the next
//! turn's (or a new task's), the effort the task's, and the account strip,
//! the plan's usage and "Resposta direta" are the composer's alone.

use dcc_core::domain::provider::ProviderDescriptor;
use gpui::{AnyElement, Context, Window};

use super::Composer;
use super::picker::PickerState;
use super::picker_host::ModelPickerHost;
use crate::data::composer_settings::EffortChoice;
use crate::data::model_picker::ModelFavorite;

impl ModelPickerHost for Composer {
    fn picker(&self) -> &PickerState {
        &self.picker
    }

    fn picker_mut(&mut self) -> &mut PickerState {
        &mut self.picker
    }

    fn picker_catalog(&self) -> Option<&[ProviderDescriptor]> {
        self.catalog.as_deref().map(Vec::as_slice)
    }

    fn picker_provider(&self) -> Option<String> {
        self.selected_provider_id()
    }

    fn picker_model(&self) -> Option<String> {
        self.selected_model_id()
    }

    fn picker_effort(&self) -> EffortChoice {
        self.effort_choice()
    }

    fn picker_effort_levels(&self) -> Vec<String> {
        self.effort_levels()
    }

    fn picker_select(&mut self, provider: String, model: Option<String>, cx: &mut Context<Self>) {
        self.select_model(provider, model, cx);
    }

    fn picker_set_effort(&mut self, choice: EffortChoice, cx: &mut Context<Self>) {
        self.set_effort(choice, cx);
    }

    fn picker_favorites(&self) -> Vec<ModelFavorite> {
        self.settings.favorites.clone()
    }

    fn picker_set_favorites(&mut self, favorites: Vec<ModelFavorite>, cx: &mut Context<Self>) {
        self.set_favorites(favorites, cx);
    }

    fn picker_fast(&self) -> Option<bool> {
        Some(self.settings.fast)
    }

    fn picker_set_fast(&mut self, fast: bool, cx: &mut Context<Self>) {
        self.set_fast(fast, cx);
    }

    fn picker_enabled(&self) -> bool {
        !self.turn_settings_disabled()
    }

    fn picker_opened(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        crate::data::ux_metrics::record("advanced_composer_control_used");
        // An agent's picker may have starred one since.
        if let Some(favorites) = saved_favorites() {
            self.settings.favorites = favorites;
        }
        self.refresh_catalog(cx);
        self.refresh_accounts(cx);
        self.refresh_account_usage(cx);
    }

    fn picker_closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus(window, cx);
    }

    fn picker_accounts(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        super::accounts::account_strip(self, cx)
    }

    fn picker_usage(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        super::account_usage::account_usage_strip(self, cx)
    }

    fn picker_hidden_line(&self, count: usize) -> Option<gpui::SharedString> {
        super::machine_scope::hidden_line(self, count)
    }
}

/// The ⭐ models as saved (none in tests), which an agent's picker shares.
pub(crate) fn saved_favorites() -> Option<Vec<ModelFavorite>> {
    (!cfg!(test)).then(|| super::settings::load_settings().favorites)
}

/// Saves the ⭐ models from an agent's picker, the rest kept.
pub(crate) fn save_favorites(favorites: Vec<ModelFavorite>) {
    if cfg!(test) {
        return;
    }
    let mut settings = super::settings::load_settings();
    settings.favorites = crate::data::model_picker::clean_favorites(favorites);
    if let Err(error) = settings.save(&crate::prefs::native_file(super::settings::SETTINGS_FILE)) {
        eprintln!("[dcc-native] could not save the model favorites: {error}");
    }
}
