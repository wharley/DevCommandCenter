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

    pub(super) fn place_element(&self) -> AnyElement {
        self.place
            .as_ref()
            .map(|(_, page, _)| page.clone().into_any_element())
            .unwrap_or_else(|| gpui::div().into_any_element())
    }
}
