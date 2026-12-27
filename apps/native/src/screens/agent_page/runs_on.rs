//! "Roda em" in the agent's editor: the composer's own model picker
//! (`composer::picker`), opened under the field. The agent keeps the pick
//! (provider, model, effort and account) until "Salvar"; the ⭐ models are
//! the composer's. Each agent runs on its own model; an agent saved before
//! with none follows the composer until one is picked.

use dcc_core::domain::provider::{ProviderAccount, ProviderDescriptor};
use gpui::{AnyElement, Context, FontWeight, SharedString, Window, div, prelude::*, px};

use super::editor::AgentEditor;
use crate::data::composer_settings::{DEFAULT_EFFORT, EffortChoice, clamp_effort};
use crate::data::model_picker::ModelFavorite;
use crate::i18n::Translate;
use crate::screens::composer::picker::PickerState;
use crate::screens::composer::picker_host::ModelPickerHost;
use crate::theme::ActiveTheme;

impl AgentEditor {
    pub(super) fn set_execution(
        &mut self,
        provider_id: Option<String>,
        model: Option<String>,
        effort: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.provider_id = provider_id;
        self.model = model;
        self.effort = effort;
        cx.notify();
    }

    /// Reads the accounts again (they may have changed in Settings, or the
    /// composer may not have read them yet).
    fn read_accounts(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.api.clone() else {
            return;
        };
        let asked = self.home.machine.clone();
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move {
                    match api.machine() {
                        // Not kept as this computer's list.
                        Some(_) => api.provider_account_list(),
                        None => api.provider_accounts(),
                    }
                })
                .await;
            if let Ok(accounts) = read {
                let _ = this.update(cx, |editor, cx| {
                    // Another computer was picked meanwhile.
                    if editor.home.machine == asked {
                        editor.accounts = accounts;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// The account a tab's model would run as: the one picked on that tab,
    /// else the agent's own on its provider, else the system login.
    fn account_for(&self, provider: &str) -> Option<String> {
        match &self.tab_account {
            Some((tab, account)) if tab == provider => account.clone(),
            _ if self.provider_id.as_deref() == Some(provider) => self.account_id.clone(),
            _ => None,
        }
    }

    /// The accounts of the tab shown, when its provider has more than the
    /// system login.
    fn tab_accounts(&self) -> Vec<&ProviderAccount> {
        let Some(provider) = self
            .catalog
            .iter()
            .find(|provider| provider.id.0 == self.picker.tab)
            .filter(|provider| provider.capabilities.supports_accounts)
        else {
            return Vec::new();
        };
        crate::data::provider_accounts::of_provider(&self.accounts, &provider.id.0)
    }

    /// The trigger's text: provider · model · effort · account.
    pub(super) fn summary(&self, cx: &gpui::App) -> SharedString {
        let Some(provider) = self
            .provider_id
            .as_deref()
            .and_then(|id| self.catalog.iter().find(|provider| provider.id.0 == id))
        else {
            return match (&self.home.machine, &self.provider_id) {
                (None, _) => cx.t("agents.editor.providerPick"),
                // Its models are still on the way, or only it has them.
                (_, Some(id)) => self.model.as_ref().unwrap_or(id).clone().into(),
                _ if self.is_new() && !self.home.read => cx.t("agents.computers.readingModels"),
                _ => cx.t("agents.computers.machineModel"),
            };
        };
        [
            Some(provider.label.clone()),
            self.model_label(),
            self.effort_label(cx),
            self.account_label(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
        .into()
    }

    /// The model's name; one the catalog does not list (yet) by its id.
    pub(super) fn model_label(&self) -> Option<String> {
        let listed = self
            .catalog
            .iter()
            .find(|provider| Some(&provider.id.0) == self.provider_id.as_ref())
            .and_then(|provider| {
                provider
                    .models
                    .iter()
                    .find(|model| Some(&model.id) == self.model.as_ref())
            });
        listed
            .map(|model| model.label.clone())
            .or_else(|| self.model.clone())
    }

    /// The effort's word, for a model with steps.
    pub(super) fn effort_label(&self, cx: &gpui::App) -> Option<String> {
        let levels = self.picker_effort_levels();
        let effort = self.effort.as_deref()?;
        let listed = self.catalog.iter().any(|provider| {
            Some(&provider.id.0) == self.provider_id.as_ref()
                && provider.models.iter().any(|model| {
                    Some(&model.id) == self.model.as_ref() && !model.effort_levels.is_empty()
                })
        });
        listed.then(|| {
            cx.t(&format!(
                "composer.effort.{}",
                clamp_effort(effort, &levels)
            ))
            .to_string()
        })
    }

    fn account_label(&self) -> Option<String> {
        let id = self.account_id.as_deref()?;
        self.accounts
            .iter()
            .find(|account| account.id == id)
            .map(|account| account.label.clone())
    }

    /// "Padrão" and each account of the tab's provider, as the composer's
    /// strip; none without accounts.
    fn account_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let accounts = self.tab_accounts();
        if accounts.is_empty() {
            return None;
        }
        let colors = cx.theme().colors.clone();
        let tab = self.picker.tab.clone();
        let shown = self.account_for(&tab);
        let choices: Vec<AnyElement> =
            std::iter::once((None, cx.t("composer.picker.accountDefault")))
                .chain(accounts.iter().map(|account| {
                    (
                        Some(account.id.clone()),
                        SharedString::from(account.label.clone()),
                    )
                }))
                .enumerate()
                .map(|(index, (id, label))| {
                    let checked = id == shown;
                    let tab = tab.clone();
                    div()
                        .id(("agent-runs-account", index))
                        .debug_selector(move || format!("agent-runs-account-{index}"))
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .h(px(24.0))
                        .px(px(8.0))
                        .rounded(px(6.0))
                        .text_size(px(11.0))
                        .cursor_pointer()
                        .when(checked, |choice| {
                            choice
                                .bg(colors.accent)
                                .text_color(colors.foreground)
                                .font_weight(FontWeight::MEDIUM)
                        })
                        .when(!checked, |choice| {
                            choice
                                .text_color(colors.muted_foreground)
                                .hover(|choice| choice.bg(colors.accent.opacity(0.6)))
                        })
                        .on_click(cx.listener(move |editor, _, _, cx| {
                            editor.tab_account = Some((tab.clone(), id.clone()));
                            // On the agent's provider it applies to its model now.
                            if editor.provider_id.as_deref() == Some(tab.as_str()) {
                                editor.account_id = id.clone();
                            }
                            cx.notify();
                        }))
                        .child(label)
                        .into_any_element()
                })
                .collect();
        Some(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(4.0))
                .px(px(8.0))
                .py(px(6.0))
                .border_b_1()
                .border_color(colors.border.opacity(0.6))
                .child(
                    div()
                        .flex_none()
                        .mr(px(4.0))
                        .text_size(px(11.0))
                        .text_color(colors.muted_foreground)
                        .child(cx.t("agents.editor.account")),
                )
                .children(choices)
                .into_any_element(),
        )
    }
}

impl ModelPickerHost for AgentEditor {
    fn picker(&self) -> &PickerState {
        &self.picker
    }

    fn picker_mut(&mut self) -> &mut PickerState {
        &mut self.picker
    }

    fn picker_catalog(&self) -> Option<&[ProviderDescriptor]> {
        // A machine's own, once read: nothing of this computer's is offered
        // there.
        self.home.read.then_some(self.catalog.as_slice())
    }

    fn picker_provider(&self) -> Option<String> {
        self.provider_id.clone()
    }

    fn picker_model(&self) -> Option<String> {
        self.model.clone()
    }

    fn picker_effort(&self) -> EffortChoice {
        EffortChoice {
            effort: self.effort.clone().unwrap_or_else(|| DEFAULT_EFFORT.into()),
            ultrathink: false,
        }
    }

    /// A model picked: the effort kept within its steps (none for a model
    /// that sets its own), the account the one for its tab.
    fn picker_select(&mut self, provider: String, model: Option<String>, cx: &mut Context<Self>) {
        let listed = self.catalog.iter().find(|entry| entry.id.0 == provider);
        let Some(model) = model.or_else(|| {
            listed
                .and_then(|entry| entry.models.first())
                .map(|model| model.id.clone())
        }) else {
            return;
        };
        let levels = listed
            .and_then(|entry| entry.models.iter().find(|found| found.id == model))
            .map(|found| found.effort_levels.clone())
            .unwrap_or_default();
        let effort = (!levels.is_empty())
            .then(|| clamp_effort(self.effort.as_deref().unwrap_or(DEFAULT_EFFORT), &levels));
        self.account_id = self.account_for(&provider);
        self.set_execution(Some(provider), Some(model), effort, cx);
    }

    fn picker_set_effort(&mut self, choice: EffortChoice, cx: &mut Context<Self>) {
        self.effort = Some(choice.effort);
        cx.notify();
    }

    fn picker_favorites(&self) -> Vec<ModelFavorite> {
        self.favorites.clone()
    }

    fn picker_set_favorites(&mut self, favorites: Vec<ModelFavorite>, cx: &mut Context<Self>) {
        crate::screens::composer::picker_composer::save_favorites(favorites.clone());
        self.favorites = favorites;
        cx.notify();
    }

    fn picker_ultrathink(&self) -> bool {
        false
    }

    fn picker_opened(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.tab_account = None;
        if let Some(favorites) = crate::screens::composer::picker_composer::saved_favorites() {
            self.favorites = favorites;
        }
        if self.home.read {
            self.read_accounts(cx);
        } else {
            self.read_home(cx);
        }
    }

    /// In the conversation's head, what changed is saved on closing.
    fn picker_closed(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.pill && self.runs_on_changed() {
            self.save(cx);
        }
    }

    fn picker_accounts(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.account_strip(cx)
    }

    /// A machine's providers are set up in Máquinas.
    fn picker_hidden_line(&self, count: usize) -> Option<SharedString> {
        Some(crate::screens::composer::machine_scope::hidden_at(
            self.home_name()?,
            count,
        ))
    }
}
