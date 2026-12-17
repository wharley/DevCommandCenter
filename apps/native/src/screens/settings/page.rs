//! A section as a page of the window, beside the rail
//! (`docs/mockups/trilho-lateral.html`, local): Máquinas, Provedores and
//! Conectores are used and looked at, not set once, so they leave the
//! dialog. The same section, its title over it, no navigation around it.

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};

use super::{SectionId, Settings};
use crate::i18n::Translate;
use crate::theme::ActiveTheme;

/// How wide a page's content reads, at most.
const CONTENT_WIDTH: f32 = 920.0;

impl Settings {
    /// The page's title and line under it.
    fn page_heading(&self, cx: &Context<Self>) -> (gpui::SharedString, gpui::SharedString) {
        match self.active {
            SectionId::Connections => (
                cx.t("settings.pages.machines.label"),
                cx.t("settings.pages.machines.description"),
            ),
            section => {
                let key = section.key();
                (
                    cx.t(&format!("settings.sections.{key}.label")),
                    cx.t(&format!("settings.sections.{key}.description")),
                )
            }
        }
    }

    pub(super) fn page_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (title, description) = self.page_heading(cx);
        let content = self.section_content(cx);
        let overlay = self.overlay(cx);
        // Provedores' head carries the choice of where (this Mac or a
        // machine) instead of a line under the title.
        let provider_head = (self.active == SectionId::Model).then(|| self.providers_page_head(cx));
        // Conectores' choice of where sits beside its title, only while
        // there is a machine (`connectors/machine_place`).
        let place = (self.active == SectionId::Integrations)
            .then(|| self.connectors_place_segments(cx))
            .flatten();
        let theme = cx.theme();
        let colors = theme.colors.clone();
        let edge = crate::ui::surface_edge(theme);
        let heading = provider_head.unwrap_or_else(|| div()
            .flex_none()
            .px(px(28.0))
            .pt(px(22.0))
            .pb(px(16.0))
            .border_b_1()
            .border_color(edge)
            .flex()
            .items_center()
            .gap(px(18.0))
            .child(
                div()
                    .child(
                        div()
                            .debug_selector(|| "settings-page-title".into())
                            .text_size(px(20.0))
                            .line_height(px(26.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .mt(px(4.0))
                            .text_size(px(12.5))
                            .line_height(px(19.0))
                            .text_color(colors.muted_foreground)
                            .child(description),
                    ),
            )
            .children(place)
            .into_any_element());
        // Provedores and Máquinas lay their list and the chosen one side
        // by side, each scrolling; the others scroll as one column.
        let body = if matches!(self.active, SectionId::Model | SectionId::Connections) {
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(content)
                .into_any_element()
        } else {
            div()
                .id("settings-page-content")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .px(px(28.0))
                .pt(px(22.0))
                .pb(px(30.0))
                .child(div().max_w(px(CONTENT_WIDTH)).child(content))
                .into_any_element()
        };
        div()
            .id("settings-page")
            .debug_selector(|| "settings-page".into())
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(colors.background)
            .text_size(px(14.0))
            .line_height(gpui::relative(1.45))
            .child(heading)
            .child(body)
            .children(overlay)
            .into_any_element()
    }
}
