//! The room's first read: gray rows in the shape of the conversation, only
//! once it takes longer than 180 ms (the mockup's loading), so a quick read
//! never flashes them. Before that, and after, nothing of it shows.

use std::time::{Duration, Instant};

use gpui::{AnyElement, Context, div, prelude::*, px, relative};

use super::room::TeamRoom;
use crate::theme::ActiveTheme;

/// How long a read goes before the rows show.
pub(crate) const LOADING_DELAY: Duration = Duration::from_millis(180);

impl TeamRoom {
    /// The rows while the room reads for the first time; `Some(empty)`
    /// before the delay (nothing, not "nada ainda").
    pub(super) fn loading_rows(&self, cx: &mut Context<Self>) -> Option<Vec<AnyElement>> {
        let since = self.first_read_since?;
        let waited = since.elapsed();
        if waited < LOADING_DELAY {
            // Shown on time even if nothing else redraws the room.
            cx.spawn(async move |room, cx| {
                cx.background_executor().timer(LOADING_DELAY - waited).await;
                // Only while it still reads: a notify rebuilds the rows.
                let _ = room.update(cx, |room, cx| {
                    if room.first_read_since.is_some() {
                        cx.notify();
                    }
                });
            })
            .detach();
            return Some(Vec::new());
        }
        let colors = cx.theme().colors.clone();
        let bar = move |width: f32| {
            div()
                .h(px(10.0))
                .w(relative(width))
                .rounded(px(5.0))
                .bg(colors.muted)
        };
        Some(
            (0..3)
                .map(|index| {
                    div()
                        .debug_selector(move || format!("room-loading-{index}"))
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .my(px(4.0))
                        .child(div().size(px(32.0)).rounded_full().bg(colors.muted))
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(bar(0.4))
                                .child(bar(0.75)),
                        )
                        .into_any_element()
                })
                .collect(),
        )
    }

    /// The first read started now (nothing read yet).
    pub(super) fn start_first_read(&mut self) {
        if self.feeds.is_empty() && self.first_read_since.is_none() {
            self.first_read_since = Some(Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use gpui::TestAppContext;

    use super::super::room_tests::agent;
    use super::LOADING_DELAY;

    #[gpui::test]
    fn a_slow_first_read_shows_gray_rows_not_nothing_yet(cx: &mut TestAppContext) {
        let team = vec![agent(
            "guide",
            "Coordenador",
            dcc_core::domain::agent_guide::GUIDE_PRESET,
            Vec::new(),
        )];
        let (page, cx) = super::super::team_hello::tests::page_with(team, cx);
        let room = page.read_with(cx, |page, _| page.room.as_ref().unwrap().0.clone());
        page.update(cx, |page, _| page.arrival.hello_seen = true);
        // Just started: nothing at all.
        room.update(cx, |room, cx| {
            room.first_read_since = Some(Instant::now());
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("room-loading-0").is_none());
        assert!(cx.debug_bounds("room-empty").is_none());
        // Past the delay: the rows.
        room.update(cx, |room, cx| {
            room.first_read_since = Some(Instant::now() - LOADING_DELAY * 2);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("room-loading-2").is_some());
        // Read: "nada ainda" when there is nothing.
        room.update(cx, |room, cx| {
            room.first_read_since = None;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("room-empty").is_some());
    }
}
