//! Settings (`SettingsDialog`): a navigation of sections in three groups
//! with a search, the chosen section's title and its content. The sections
//! arrive one by one (screen 9g); the navigation only lists the ones the
//! native app has.

mod agents;
mod appearance;
mod cleanup_alert;
mod code_accounts;
mod computer;
mod connections;
mod connectors;
mod decision;
mod experimental;
mod general;
mod git;
mod languages;
mod memory;
mod nav;
mod page;
mod place_seg;
mod preview;
mod providers;
pub(crate) use providers::{ChipTone, chip};
mod room_notices;
mod shortcuts;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_always_on;
#[cfg(test)]
mod tests_code_accounts;
#[cfg(test)]
mod tests_computer;
#[cfg(test)]
mod tests_connections;
#[cfg(test)]
mod tests_connectors;
#[cfg(test)]
mod tests_machine_browser;
#[cfg(test)]
mod tests_machine_health;
#[cfg(test)]
mod tests_machine_memory;
#[cfg(test)]
mod tests_machine_page;
#[cfg(test)]
mod tests_machine_ready;
#[cfg(test)]
mod tests_mcp_advanced;
#[cfg(test)]
mod tests_providers;
#[cfg(test)]
mod tests_providers_machine;
#[cfg(test)]
mod tests_servers;
mod version;
mod view;
mod voice;
mod voice_terms;

use gpui::{AppContext, Context, Entity, EventEmitter, ScrollHandle, Subscription, Window};

use crate::i18n::Locale;
use crate::theme::{Density, ThemePreference};
use crate::ui::text_input::{TextInput, TextInputEvent};

pub enum SettingsEvent {
    Closed,
    /// "Abrir atalhos": the cheatsheet over Settings.
    OpenShortcuts,
    Theme(ThemePreference),
    Locale(Locale),
    Density(Density),
    /// A model of "Provedores" is the default for new tasks.
    DefaultPick(crate::data::provider_selection::Pick),
    /// A provider turned on or off, rechecked or launched another way: the
    /// composer reads the catalog again.
    ProvidersChanged,
    /// "Abrir em Provedores" on a machine's page: Provedores "em" it.
    ProvidersOnMachine(String),
    /// "+" beside the places of Provedores: Máquinas, adding one.
    AddMachine,
    /// "Lista de conectores" on Preparar: Conectores on that machine.
    ConnectorsOnMachine(String),
    /// "Ver" on a host in Preparar: "Contas de código" on that machine.
    CodeAccountsOnMachine(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Workspace,
    Services,
    Advanced,
}

impl Group {
    pub const ALL: [Group; 3] = [Group::Workspace, Group::Services, Group::Advanced];

    pub fn key(self) -> &'static str {
        match self {
            Group::Workspace => "workspace",
            Group::Services => "services",
            Group::Advanced => "advanced",
        }
    }
}

/// `SettingsSectionId`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionId {
    General,
    Agents,
    Appearance,
    Model,
    DecisionProvider,
    AiMemory,
    Integrations,
    ComputerUse,
    Connections,
    Shortcuts,
    Git,
    Languages,
    Experimental,
    Account,
    Voice,
}

impl SectionId {
    /// The desktop's id (`settings.sections.<id>`, `keywords.<id>`).
    pub fn key(self) -> &'static str {
        match self {
            SectionId::General => "general",
            SectionId::Agents => "agents",
            SectionId::Appearance => "appearance",
            SectionId::Model => "model",
            SectionId::DecisionProvider => "decisionProvider",
            SectionId::AiMemory => "aiMemory",
            SectionId::Integrations => "integrations",
            SectionId::ComputerUse => "computerUse",
            SectionId::Connections => "connections",
            SectionId::Shortcuts => "shortcuts",
            SectionId::Git => "git",
            SectionId::Languages => "languages",
            SectionId::Experimental => "experimental",
            SectionId::Account => "account",
            SectionId::Voice => "voice",
        }
    }

    pub fn group(self) -> Group {
        match self {
            SectionId::General
            | SectionId::Agents
            | SectionId::Appearance
            | SectionId::Shortcuts
            | SectionId::Voice => Group::Workspace,
            SectionId::Git | SectionId::Languages | SectionId::Experimental => Group::Advanced,
            _ => Group::Services,
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            SectionId::General => "wrench",
            SectionId::Agents => "bot",
            SectionId::Appearance => "sun-medium",
            SectionId::Model => "sparkles",
            SectionId::DecisionProvider => "brain-circuit",
            SectionId::AiMemory => "database",
            SectionId::Integrations => "cable",
            SectionId::ComputerUse => "monitor-cog",
            SectionId::Connections => "server",
            SectionId::Shortcuts => "keyboard",
            SectionId::Git => "git-branch",
            SectionId::Languages => "braces",
            SectionId::Experimental => "package",
            SectionId::Account => "circle-user-round",
            SectionId::Voice => "mic",
        }
    }
}

/// The sections, in the desktop's array order (all of them now).
pub const AVAILABLE: [SectionId; 15] = [
    SectionId::General,
    SectionId::Agents,
    SectionId::Appearance,
    SectionId::Model,
    SectionId::DecisionProvider,
    SectionId::AiMemory,
    SectionId::Integrations,
    SectionId::ComputerUse,
    SectionId::Connections,
    SectionId::Shortcuts,
    SectionId::Voice,
    SectionId::Git,
    SectionId::Languages,
    SectionId::Experimental,
    SectionId::Account,
];

/// Sections that are pages of their own, beside the rail, and not in the
/// dialog's navigation: Provedores and Conectores (Máquinas is the page side
/// of Conexões).
pub const PAGES: [SectionId; 2] = [SectionId::Model, SectionId::Integrations];

pub struct Settings {
    active: SectionId,
    /// Shown as a page in the window (Máquinas, Provedores, Conectores), not
    /// as the dialog.
    page: bool,
    search: Entity<TextInput>,
    /// The open task's name and checkout, for the navigation's footer.
    workspace: (Option<String>, Option<String>),
    /// The open session, for the advanced MCP panel.
    session: crate::data::mcp_advanced::SessionContext,
    /// What `prefs` holds now (the dialog shows it, the shell keeps it).
    theme: ThemePreference,
    locale: Locale,
    density: Density,
    metrics: std::collections::HashMap<String, crate::data::ux_metrics::Metric>,
    scroll: ScrollHandle,
    general: general::General,
    voice: voice::VoicePage,
    voice_terms: voice_terms::VoiceTerms,
    cleanup: cleanup_alert::CleanupSettings,
    shortcuts: shortcuts::Shortcuts,
    providers: providers::Providers,
    decision: decision::Decision,
    memory: memory::Memory,
    code_accounts: code_accounts::CodeAccounts,
    connectors: connectors::Connectors,
    computer: computer::Computer,
    connections: connections::Connections,
    languages: languages::Languages,
    /// "Automação do projeto" over Settings.
    automation: Option<(
        Entity<crate::screens::automation::ProjectAutomation>,
        Subscription,
    )>,
    _search_events: Subscription,
}

impl EventEmitter<SettingsEvent> for Settings {}

pub struct SettingsState {
    pub theme: ThemePreference,
    pub locale: Locale,
    pub density: Density,
    /// The task's name and checkout.
    pub workspace: (Option<String>, Option<String>),
    /// New tasks' provider and model.
    pub default_pick: Option<crate::data::provider_selection::Pick>,
    /// The open task's project and session.
    pub session: crate::data::mcp_advanced::SessionContext,
}

impl Settings {
    /// `section` is the one asked for (`openSettingsSection`); one the
    /// native app does not have yet opens the first it has.
    pub fn new(
        state: SettingsState,
        section: Option<SectionId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = crate::i18n::Translate::t(&**cx, "settings.navigation.search");
        let search = cx.new(|cx| TextInput::new(window, cx).with_placeholder(placeholder));
        let events = cx.subscribe(&search, |settings, input, event, cx| match event {
            TextInputEvent::Changed => cx.notify(),
            // A search with text clears first; Esc again closes.
            TextInputEvent::Cancelled => {
                if input.read(cx).text().is_empty() {
                    cx.emit(SettingsEvent::Closed);
                } else {
                    input.update(cx, |input, cx| input.set_text("", cx));
                    cx.notify();
                }
            }
            TextInputEvent::Submitted => settings.select_first_match(cx),
            TextInputEvent::Blurred => {}
        });
        let active = section
            .filter(|section| AVAILABLE.contains(section))
            .unwrap_or(AVAILABLE[0]);
        let mut settings = Self {
            active,
            page: false,
            search,
            workspace: state.workspace,
            session: state.session,
            theme: state.theme,
            locale: state.locale,
            density: state.density,
            metrics: crate::data::ux_metrics::read(),
            scroll: ScrollHandle::new(),
            voice: Default::default(),
            voice_terms: voice_terms::VoiceTerms::new(window, cx),
            general: general::General::new(if cfg!(test) {
                None
            } else {
                crate::data::desktop_api::DesktopApi::load()
            }),
            cleanup: cleanup_alert::CleanupSettings::load(),
            shortcuts: shortcuts::Shortcuts::new(cx),
            providers: providers::Providers::new(state.default_pick, window, cx),
            decision: decision::Decision::new(window, cx),
            memory: memory::Memory::new(window, cx),
            code_accounts: code_accounts::CodeAccounts::default(),
            connectors: connectors::Connectors::new(window, cx),
            computer: computer::Computer::default(),
            connections: connections::Connections::new(window, cx),
            languages: languages::Languages::default(),
            automation: None,
            _search_events: events,
        };
        settings.load_general(cx);
        if let Some(updater) = crate::app::updater::updater(cx) {
            cx.observe(&updater, |_, _, cx| cx.notify()).detach();
        }
        settings.load_shortcuts(cx);
        settings.load_providers(cx);
        settings.load_decision(cx);
        settings.load_memory(cx);
        if settings.active == SectionId::Account {
            settings.ensure_code_accounts(cx);
        }
        if settings.active == SectionId::Integrations {
            settings.ensure_connectors(cx);
        }
        if settings.active == SectionId::ComputerUse {
            settings.ensure_computer(cx);
        }
        if settings.active == SectionId::Connections {
            settings.ensure_connections(cx);
        }
        if settings.active == SectionId::Model {
            settings.ensure_provider_places(cx);
        }
        settings
    }

    /// Provedores lists the places it shows (this Mac and each machine)
    /// and this Mac's CLIs' versions.
    fn ensure_provider_places(&mut self, cx: &mut Context<Self>) {
        self.load_machines(cx);
        self.load_mac_cli(cx);
    }

    #[cfg(test)]
    pub fn set_api(
        &mut self,
        api: crate::data::desktop_api::DesktopApi,
        data_dir: std::path::PathBuf,
        cx: &mut Context<Self>,
    ) {
        self.providers
            .set_runtime_path(data_dir.join("provider-runtime.json"));
        self.general.set_api(api, data_dir);
        self.load_general(cx);
        self.load_shortcuts(cx);
        self.load_providers(cx);
        self.load_decision(cx);
        self.load_memory(cx);
        self.code_accounts.reset();
        if self.active == SectionId::Account {
            self.ensure_code_accounts(cx);
        }
        self.connectors.reset();
        if self.active == SectionId::Integrations {
            self.ensure_connectors(cx);
        }
        self.computer = computer::Computer::default();
        if self.active == SectionId::ComputerUse {
            self.ensure_computer(cx);
        }
        self.connections.reset();
        if self.active == SectionId::Connections {
            self.ensure_connections(cx);
        }
        if self.active == SectionId::Model {
            self.ensure_provider_places(cx);
        }
    }

    pub fn search_input(&self) -> Entity<TextInput> {
        self.search.clone()
    }

    fn select(&mut self, section: SectionId, cx: &mut Context<Self>) {
        self.active = section;
        if section == SectionId::Account {
            self.ensure_code_accounts(cx);
        }
        if section == SectionId::Integrations {
            self.ensure_connectors(cx);
        }
        if section == SectionId::ComputerUse {
            self.ensure_computer(cx);
        }
        if section == SectionId::Connections {
            self.ensure_connections(cx);
        }
        if section == SectionId::Languages {
            self.ensure_languages(cx);
        }
        if section == SectionId::Model {
            self.ensure_provider_places(cx);
        }
        // A new section starts at its top.
        self.scroll
            .set_offset(gpui::point(gpui::px(0.0), gpui::px(0.0)));
        cx.notify();
    }

    /// The section as a page of the window, without the dialog around it.
    pub fn into_page(mut self) -> Self {
        self.page = true;
        self
    }

    /// The section a page shows.
    pub fn section(&self) -> SectionId {
        self.active
    }

    fn select_first_match(&mut self, cx: &mut Context<Self>) {
        if let Some(first) = self.matches(cx).first().copied() {
            self.select(first, cx);
        }
    }

    pub(super) fn set_theme(&mut self, theme: ThemePreference, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.emit(SettingsEvent::Theme(theme));
        cx.notify();
    }

    pub(super) fn set_locale(&mut self, locale: Locale, cx: &mut Context<Self>) {
        self.locale = locale;
        cx.emit(SettingsEvent::Locale(locale));
        cx.notify();
    }

    pub(super) fn set_density(&mut self, density: Density, cx: &mut Context<Self>) {
        self.density = density;
        cx.emit(SettingsEvent::Density(density));
        cx.notify();
    }

    pub(super) fn reset_metrics(&mut self, cx: &mut Context<Self>) {
        crate::data::ux_metrics::reset();
        self.metrics.clear();
        cx.notify();
    }
}

/// A removal waiting for its confirmation, for the tests.
#[cfg(test)]
fn connectors_confirm_remove(view: crate::data::connectors::View) -> connectors::Confirm {
    connectors::Confirm::Remove(view)
}
