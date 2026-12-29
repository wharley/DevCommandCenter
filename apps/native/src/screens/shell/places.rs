//! The pages beside the rail: Máquinas, Provedores and Conectores, each a
//! settings section shown as a page (`Settings::into_page`). One is kept
//! while another place is on screen, so coming back finds it as it was.

use gpui::{AnyElement, AppContext, Context, Entity, IntoElement, Subscription, Window};

use super::{Shell, Surface};
use crate::screens::settings::{SectionId, Settings};

pub(super) type OpenPlace = (SectionId, Entity<Settings>, Subscription);

impl Shell {
    pub(super) fn open_place(
        &mut self,
        section: SectionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.place.as_ref().map(|(open, ..)| *open) != Some(section) {
            let state = self.settings_state(cx);
            let page = cx.new(|cx| Settings::new(state, Some(section), window, cx).into_page());
            let events = cx.subscribe_in(&page, window, |shell, _, event, window, cx| {
                shell.on_settings_event(event, true, window, cx)
            });
            self.place = Some((section, page, events));
        }
        self.show(Surface::Place(section), cx);
    }

    /// "Preparar a VPS" of a machine, over Provedores on that machine.
    pub(super) fn prepare_machine(
        &mut self,
        machine: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_place(SectionId::Model, window, cx);
        if let Some((_, page, _)) = &self.place {
            page.update(cx, |settings, cx| settings.prepare_machine(&machine, cx));
        }
    }

    /// "Conectores da VPS": Conectores on that machine.
    pub(super) fn open_machine_connectors(
        &mut self,
        machine: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_place(SectionId::Integrations, window, cx);
        if let Some((_, page, _)) = &self.place {
            page.update(cx, |settings, cx| {
                settings.set_connectors_place(Some(machine), cx)
            });
        }
    }

    pub(super) fn place_element(&self) -> AnyElement {
        self.place
            .as_ref()
            .map(|(_, page, _)| page.clone().into_any_element())
            .unwrap_or_else(|| gpui::div().into_any_element())
    }

    /// An area of its own on screen (PRs, Agentes, Anotações, Skills, Máquinas,
    /// Provedores, Conectores): the rail alone, the area's own list beside it.
    pub(super) fn on_area(&self) -> bool {
        matches!(
            self.surface,
            Surface::Agent | Surface::PullRequests | Surface::Notes | Surface::Skills | Surface::Place(_)
        )
    }

    /// What the sidebar occupies: the rail alone on an area's page.
    pub(super) fn sidebar_width(&self) -> f32 {
        if self.on_area() {
            crate::screens::sidebar::RAIL_WIDTH
        } else {
            self.layout.sidebar_rail_width()
        }
    }
}
