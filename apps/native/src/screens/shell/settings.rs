//! Settings over the window (`setIsSettingsOpen`): the sidebar's gear, the
//! palette and Feedback's "Abrir Configurações" open it. What it changes is
//! applied at once and kept in the preferences: the theme, the language
//! (text built when a view opened keeps its language until it reopens) and
//! the density.

use gpui::{AnyElement, AppContext, Context, Entity, IntoElement, Subscription, Window};

use super::Shell;
use crate::data::mcp_advanced::SessionContext;
use crate::prefs::Prefs;
use crate::screens::settings::{PAGES, SectionId, Settings, SettingsEvent, SettingsState};

pub(super) type OpenSettings = (Entity<Settings>, Subscription);

impl Shell {
    pub(super) fn open_settings(
        &mut self,
        section: Option<SectionId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Provedores and Conectores are pages beside the rail now.
        if let Some(section) = section.filter(|section| PAGES.contains(section)) {
            self.open_place(section, window, cx);
            return;
        }
        if self.settings.is_some() {
            return;
        }
        let state = self.settings_state(cx);
        let settings = cx.new(|cx| Settings::new(state, section, window, cx));
        let events = cx.subscribe_in(&settings, window, |shell, _, event, window, cx| {
            shell.on_settings_event(event, false, window, cx)
        });
        self.settings = Some((settings, events));
        cx.notify();
    }

    /// What Settings opens with: the preferences and the task on screen.
    pub(super) fn settings_state(&self, cx: &Context<Self>) -> SettingsState {
        let conversation = self.conversation.read(cx);
        let root = conversation.workspace_path();
        let name = conversation
            .data()
            .and_then(|data| self.sidebar.read(cx).task_name(&data.task_id));
        let session = conversation
            .data()
            .map(|data| SessionContext {
                project_id: self
                    .sidebar
                    .read(cx)
                    .tasks()
                    .iter()
                    .find(|task| task.id == data.task_id)
                    .map(|task| task.project_id.clone()),
                session_id: data.session_id.clone(),
                provider_id: data.provider_id.clone(),
                created_at: data.session_id.as_ref().and_then(|id| {
                    data.sessions
                        .iter()
                        .find(|row| &row.id == id)
                        .map(|row| row.created_at.clone())
                }),
            })
            .unwrap_or_default();
        SettingsState {
            theme: self.prefs.theme,
            locale: self.prefs.locale,
            density: self.prefs.density,
            workspace: (name, root),
            default_pick: conversation.composer.read(cx).settings.global_pick.clone(),
            session,
        }
    }

    /// What Settings changed, from the dialog or a page (a page never
    /// closes: it stays until another place is picked).
    pub(super) fn on_settings_event(
        &mut self,
        event: &SettingsEvent,
        from_page: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SettingsEvent::Closed if from_page => {}
            SettingsEvent::Closed => self.settings = None,
            SettingsEvent::OpenShortcuts => self.shortcuts_open = true,
            SettingsEvent::DefaultPick(pick) => {
                let composer = self.conversation.read(cx).composer.clone();
                composer.update(cx, |composer, cx| {
                    composer.set_default_pick(pick.clone(), cx)
                });
            }
            SettingsEvent::ProvidersChanged => {
                let composer = self.conversation.read(cx).composer.clone();
                composer.update(cx, |composer, cx| composer.invalidate_catalog(cx));
            }
            SettingsEvent::ProvidersOnMachine(machine) => {
                // After this event: the page that sent it is replaced.
                let machine = machine.clone();
                cx.defer_in(window, move |shell, window, cx| {
                    shell.open_place(crate::screens::settings::SectionId::Model, window, cx);
                    if let Some((_, page, _)) = &shell.place {
                        page.update(cx, |page, cx| page.set_providers_place(Some(machine), cx));
                    }
                });
            }
            SettingsEvent::ConnectorsOnMachine(machine) => {
                let machine = machine.clone();
                cx.defer_in(window, move |shell, window, cx| {
                    shell.open_place(
                        crate::screens::settings::SectionId::Integrations,
                        window,
                        cx,
                    );
                    if let Some((_, page, _)) = &shell.place {
                        page.update(cx, |page, cx| page.set_connectors_place(Some(machine), cx));
                    }
                });
            }
            SettingsEvent::CodeAccountsOnMachine(machine) => {
                let machine = machine.clone();
                cx.defer_in(window, move |shell, window, cx| {
                    let section = Some(crate::screens::settings::SectionId::Account);
                    shell.open_settings(section, window, cx);
                    if let Some((settings, _)) = &shell.settings {
                        settings.update(cx, |settings, cx| {
                            settings.set_code_accounts_place(Some(machine), cx)
                        });
                    }
                });
            }
            SettingsEvent::AddMachine => {
                cx.defer_in(window, move |shell, window, cx| {
                    shell.open_place(crate::screens::settings::SectionId::Connections, window, cx);
                    if let Some((_, page, _)) = &shell.place {
                        page.update(cx, |page, cx| page.start_adding_machine(cx));
                    }
                });
            }
            SettingsEvent::Theme(theme) => {
                self.update_prefs(|prefs| prefs.theme = *theme);
                crate::theme::Theme::init(*theme, cx);
                crate::theme::Theme::sync_with_window(window, cx);
            }
            SettingsEvent::Locale(locale) => {
                self.update_prefs(|prefs| prefs.locale = *locale);
                crate::i18n::I18n::init(*locale, cx);
            }
            SettingsEvent::Density(density) => {
                self.update_prefs(|prefs| prefs.density = *density);
                cx.set_global(*density);
            }
        }
        cx.refresh_windows();
        cx.notify();
    }

    fn update_prefs(&mut self, change: impl FnOnce(&mut Prefs)) {
        let mut prefs = self.prefs.clone();
        change(&mut prefs);
        self.prefs = prefs;
        if let Err(error) = self.prefs.save(&self.prefs_path) {
            eprintln!("[dcc-native] could not save the preferences: {error}");
        }
    }

    pub(super) fn settings_overlay(&self) -> Option<AnyElement> {
        self.settings
            .as_ref()
            .map(|(settings, _)| settings.clone().into_any_element())
    }
}
