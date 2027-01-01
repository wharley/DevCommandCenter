//! What the next turn runs with: the provider catalog read from the desktop
//! (the phone's `/api/v1/mobile/catalog`, a minute at a time) and the
//! composer's choices (`data::composer_settings`), resolved like the
//! desktop's composer does.

use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use dcc_core::domain::provider::{
    ProviderApprovalPolicy, ProviderDescriptor, ProviderModelDescriptor, TurnControlSupport,
};
use gpui::Context;

use super::Composer;
use crate::data::composer_settings::{self, ComposerSettings, DEFAULT_EFFORT_LEVELS, EffortChoice};
use crate::data::desktop_api::{DesktopApi, TurnOptions};
use crate::prefs;

/// The catalog is read again after this.
const CATALOG_STALE: Duration = Duration::from_secs(60);
pub(super) const SETTINGS_FILE: &str = "composer-settings.json";

pub(crate) fn load_settings() -> ComposerSettings {
    if cfg!(test) {
        return ComposerSettings::default();
    }
    ComposerSettings::load(&prefs::native_file(SETTINGS_FILE))
}

/// The choices as the last composer that changed one saved them, counted:
/// the main window's, the quick one and a floating conversation's share them.
fn latest() -> MutexGuard<'static, (u64, ComposerSettings)> {
    static LATEST: LazyLock<Mutex<(u64, ComposerSettings)>> = LazyLock::new(Default::default);
    LATEST.lock().unwrap_or_else(|broken| broken.into_inner())
}

impl Composer {
    /// Takes what another composer saved since, so saving here never puts
    /// an older choice back.
    pub(super) fn catch_up_settings(&mut self) {
        let latest = latest();
        if latest.0 > self.settings_seen {
            self.settings = latest.1.clone();
            self.settings_seen = latest.0;
        }
    }

    pub(super) fn task(&self) -> &str {
        self.session.task_id.as_deref().unwrap_or_default()
    }

    /// The conversation's pick in the picker, while it still applies.
    fn selection(&self) -> Option<&composer_settings::Selection> {
        let session = self.session.session_id.as_deref()?;
        let provider = self.session.provider_id.as_deref()?;
        self.settings.selection(session, provider)
    }

    /// A task with no conversation yet: the project's last pick, else the
    /// global one (`draftProviderId` / `draftModelId`).
    pub(crate) fn new_task_pick(&self) -> Option<crate::data::provider_selection::Pick> {
        let start = self.session.start.as_ref()?;
        crate::data::provider_selection::new_task_pick(
            self.catalog.as_deref()?,
            self.settings.project_pick(&start.project_id),
            self.settings.global_pick.as_ref(),
        )
    }

    /// The provider the next turn runs on: the pick, else the session's.
    pub(crate) fn selected_provider_id(&self) -> Option<String> {
        if self.session.session_id.is_none() {
            return self.new_task_pick().map(|pick| pick.provider_id);
        }
        self.selection()
            .map(|selection| selection.provider_id.clone())
            .or_else(|| self.session.provider_id.clone())
    }

    pub(crate) fn selected_model_id(&self) -> Option<String> {
        if self.session.session_id.is_none() {
            return self.new_task_pick().map(|pick| pick.model_id);
        }
        match self.selection() {
            Some(selection) => selection.model_id.clone(),
            None => self.session.model.clone(),
        }
    }

    pub(crate) fn provider(&self) -> Option<&ProviderDescriptor> {
        let id = self.selected_provider_id()?;
        self.catalog
            .as_ref()?
            .iter()
            .find(|provider| provider.id.0 == id)
    }

    pub(crate) fn model(&self) -> Option<&ProviderModelDescriptor> {
        let id = self.selected_model_id()?;
        self.provider()?.models.iter().find(|model| model.id == id)
    }

    /// The picker chose a provider (its first model) or a model.
    pub(crate) fn select_model(
        &mut self,
        provider_id: String,
        model_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let model_id = model_id.or_else(|| {
            self.catalog
                .as_ref()?
                .iter()
                .find(|provider| provider.id.0 == provider_id)?
                .models
                .first()
                .map(|model| model.id.clone())
        });
        // Every explicit pick is the default for new tasks, here and elsewhere.
        if let Some(model) = model_id.clone() {
            let project = self.session.project_id.clone();
            self.settings.remember_pick(
                project.as_deref(),
                crate::data::provider_selection::Pick {
                    provider_id: provider_id.clone(),
                    model_id: model,
                },
            );
        }
        if let (Some(session), Some(session_provider)) = (
            self.session.session_id.clone(),
            self.session.provider_id.clone(),
        ) {
            self.settings.set_selection(
                &session,
                composer_settings::Selection {
                    provider_id,
                    model_id,
                    session_provider_id: session_provider,
                },
            );
        }
        self.save_settings();
        cx.notify();
    }

    pub(crate) fn set_effort(&mut self, choice: EffortChoice, cx: &mut Context<Self>) {
        let task = self.task().to_string();
        self.settings.set_effort(&task, choice);
        self.save_settings();
        cx.notify();
    }

    pub(crate) fn set_fast(&mut self, fast: bool, cx: &mut Context<Self>) {
        self.settings.fast = fast;
        self.save_settings();
        cx.notify();
    }

    pub(crate) fn set_favorites(
        &mut self,
        favorites: Vec<crate::data::model_picker::ModelFavorite>,
        cx: &mut Context<Self>,
    ) {
        self.settings.favorites = crate::data::model_picker::clean_favorites(favorites);
        self.save_settings();
        cx.notify();
    }

    /// `selectedModel?.effortLevels ?? DEFAULT_EFFORT_LEVELS`
    pub(crate) fn effort_levels(&self) -> Vec<String> {
        match self.model() {
            Some(model) => model.effort_levels.clone(),
            None => DEFAULT_EFFORT_LEVELS
                .iter()
                .map(|level| level.to_string())
                .collect(),
        }
    }

    pub(crate) fn effort_choice(&self) -> EffortChoice {
        self.settings.effort(self.task())
    }

    /// The effort the chip shows (`ultrathink` when picked).
    pub(crate) fn effort_label_id(&self) -> String {
        let choice = self.effort_choice();
        if choice.ultrathink {
            "ultrathink".into()
        } else {
            composer_settings::clamp_effort(&choice.effort, &self.effort_levels())
        }
    }

    pub(crate) fn supported_policies(&self) -> Vec<ProviderApprovalPolicy> {
        self.provider()
            .map(|provider| provider.capabilities.approval_policies.clone())
            .unwrap_or_default()
    }

    pub(crate) fn approval(&self) -> Option<ProviderApprovalPolicy> {
        let provider = self.selected_provider_id()?;
        self.settings
            .approval(self.task(), &provider, &self.supported_policies())
    }

    pub(crate) fn set_approval(&mut self, policy: ProviderApprovalPolicy, cx: &mut Context<Self>) {
        if self.turn_settings_disabled() {
            return;
        }
        let Some(provider) = self.selected_provider_id() else {
            return;
        };
        let task = self.task().to_string();
        self.settings.set_approval(&task, &provider, policy);
        self.save_settings();
        cx.notify();
    }

    pub(crate) fn plan_mode(&self) -> bool {
        // The quick bar has no "Planejar": nothing there would turn it off.
        !self.quick
            && self
                .settings
                .plan(self.task(), self.session.session_id.as_deref())
    }

    /// The input's hint: planning, a resident agent's own conversation
    /// (no code there), or asking for changes.
    pub(crate) fn placeholder_key(&self, plan: bool) -> &'static str {
        if self.quick {
            "quickComposer.placeholder"
        } else if plan {
            "composer.placeholder.plan"
        } else if self.float {
            if self.session.running {
                "floatChat.placeholder.working"
            } else {
                "floatChat.placeholder.next"
            }
        } else if crate::data::agent_conversation::is_agent_home(self.session.project_id.as_deref())
        {
            "composer.placeholder.agent"
        } else if self.without_project() {
            if self.session.session_id.is_some() {
                "composer.placeholder.conversationNext"
            } else {
                "composer.placeholder.conversation"
            }
        } else {
            "composer.placeholder.default"
        }
    }

    pub(crate) fn plan_is_prompt_fallback(&self) -> bool {
        self.provider().is_some_and(|provider| {
            provider.capabilities.plan_mode_support == TurnControlSupport::PromptFallback
        })
    }

    pub(crate) fn toggle_plan(&mut self, cx: &mut Context<Self>) {
        if self.turn_settings_disabled() {
            return;
        }
        crate::data::ux_metrics::record("advanced_composer_control_used");
        let on = !self.plan_mode();
        let task = self.task().to_string();
        let session = self.session.session_id.clone();
        self.settings.set_plan(&task, session.as_deref(), on);
        self.save_settings();
        let placeholder = cx_t(cx, self.placeholder_key(on));
        self.input
            .update(cx, |input, cx| input.set_placeholder(placeholder, cx));
        cx.notify();
    }

    /// Settings → Providers chose the default for new tasks.
    pub(crate) fn set_default_pick(
        &mut self,
        pick: crate::data::provider_selection::Pick,
        cx: &mut Context<Self>,
    ) {
        self.settings.global_pick = Some(pick);
        self.save_settings();
        cx.notify();
    }

    /// Settings changed a provider: the catalog is read again.
    pub(crate) fn invalidate_catalog(&mut self, cx: &mut Context<Self>) {
        self.catalog_at = None;
        self.refresh_catalog(cx);
    }

    pub(super) fn save_settings(&mut self) {
        if cfg!(test) {
            return;
        }
        let mut latest = latest();
        latest.0 += 1;
        latest.1 = self.settings.clone();
        self.settings_seen = latest.0;
        drop(latest);
        if let Err(error) = self.settings.save(&prefs::native_file(SETTINGS_FILE)) {
            eprintln!("[dcc-native] could not save the composer settings: {error}");
        }
    }

    /// The choices a send carries (`submitFromComposer`'s envelope).
    pub(crate) fn turn_options(&self, prompt: &str) -> TurnOptions {
        let choice = self.effort_choice();
        let provider_id = self
            .selected_provider_id()
            .filter(|id| Some(id) != self.session.provider_id.as_ref());
        let model = self
            .selected_model_id()
            .filter(|id| provider_id.is_some() || Some(id) != self.session.model.as_ref());
        let delegation = self.catalog.as_ref().and_then(|catalog| {
            dcc_core::domain::turn_instructions::resolve_delegate_task_tool_instructions(
                self.provider(),
                catalog,
            )
        });
        TurnOptions {
            provider_id,
            model,
            tool_instructions: delegation,
            effort: Some(composer_settings::effective_effort(
                &choice.effort,
                &self.effort_levels(),
                choice.ultrathink,
                prompt,
            )),
            approval_policy: self
                .approval()
                .map(|policy| composer_settings::policy_key(policy).to_string()),
            plan_mode: self.plan_mode(),
            fast_mode: self.settings.fast,
            // Read at each send: Settings may have just changed it.
            provider_runtime: self
                .provider()
                .map(|provider| self.runtime_with_account(provider)),
        }
    }

    /// A retry runs as a plain turn (`buildAnnotationTurn`): stored effort
    /// and approval, no plan, no fast mode.
    pub(crate) fn retry_options(&self, prompt: &str) -> TurnOptions {
        TurnOptions {
            plan_mode: false,
            fast_mode: false,
            ..self.turn_options(prompt)
        }
    }

    /// Reads the catalog when there is none or it is a minute old.
    pub(crate) fn refresh_catalog(&mut self, cx: &mut Context<Self>) {
        if self.catalog_loading
            || self
                .catalog_at
                .is_some_and(|at| at.elapsed() < CATALOG_STALE)
        {
            return;
        }
        self.catalog_loading = true;
        let endpoint = self.endpoint.clone();
        if let Some(machine) = endpoint.clone().filter(|api| api.machine().is_some()) {
            self.refresh_machine_catalog(machine, cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            let db_path = crate::data::loader::database_path();
            let offline_path = db_path.clone();
            let live = cx
                .background_executor()
                .spawn(async move {
                    match endpoint
                        .or_else(DesktopApi::load)
                        .map(|api| api.providers())
                    {
                        Some(Ok(providers)) => Ok(providers),
                        // A closed desktop: the built-in list with the
                        // person's on/off switches, at once.
                        _ => Err(crate::data::provider_catalog::offline(&offline_path)),
                    }
                })
                .await;
            let offline = match live {
                Ok(mut providers) => {
                    crate::data::provider_runtime::load().apply_executable_health(&mut providers);
                    let _ = this.update(cx, |this, cx| {
                        // The task moved to a machine meanwhile.
                        if this.machine().is_some() {
                            return;
                        }
                        this.catalog_loading = false;
                        this.catalog = Some(Arc::new(providers));
                        this.catalog_at = Some(Instant::now());
                        this.refresh_cli_models(cx);
                        cx.notify();
                    });
                    return;
                }
                Err(offline) => offline,
            };
            if this
                .update(cx, |this, cx| {
                    if this.machine().is_some() {
                        return;
                    }
                    this.catalog = Some(Arc::new(offline));
                    cx.notify();
                })
                .is_err()
            {
                return;
            }
            // Then the same list with each provider's health checked here, so
            // those not installed or signed in move to "precisam de configuração".
            let checked = if cfg!(test) {
                None
            } else {
                cx.background_executor()
                    .spawn(async move { crate::data::provider_catalog::checked(&db_path) })
                    .await
            };
            let _ = this.update(cx, |this, cx| {
                if this.machine().is_some() {
                    return;
                }
                this.catalog_loading = false;
                if let Some(mut providers) = checked {
                    crate::data::provider_runtime::load().apply_executable_health(&mut providers);
                    this.catalog = Some(Arc::new(providers));
                    this.catalog_at = Some(Instant::now());
                    this.refresh_cli_models(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Composer {
    /// The machine's own catalog, as its DCC reads it there: no executable
    /// path, model list or account of this computer goes over it. A machine
    /// that does not answer leaves the picker as it was.
    fn refresh_machine_catalog(&mut self, machine: DesktopApi, cx: &mut Context<Self>) {
        let asked = machine.machine().map(str::to_owned);
        if let super::machine_scope::MachineRead::Failed(_) = self.machine_accounts.read {
            self.machine_accounts.read = super::machine_scope::MachineRead::Reading;
        }
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move {
                    let local = DesktopApi::load();
                    super::machine_scope::read_machine(&machine, local.as_ref())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // Another place was opened while this one was read.
                if this.machine().map(str::to_owned) != asked {
                    return;
                }
                this.catalog_loading = false;
                match read {
                    Ok((providers, accounts)) => {
                        this.catalog = Some(Arc::new(providers));
                        this.catalog_at = Some(Instant::now());
                        this.machine_accounts = accounts;
                    }
                    Err(error) => {
                        this.machine_accounts.read =
                            super::machine_scope::MachineRead::Failed(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn cx_t(cx: &gpui::App, key: &str) -> gpui::SharedString {
    use crate::i18n::Translate;
    cx.t(key)
}
