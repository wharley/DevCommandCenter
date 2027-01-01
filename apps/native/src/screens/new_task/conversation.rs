//! "Converse sem projeto": the link under the project menu, the menu's first
//! row and ⌥⌘N start a conversation that belongs to no repository
//! (`docs/mockups/conversa-sem-projeto.html`, screen 1, local).

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};

use super::{NewTaskEvent, NewTaskView};
use crate::data::desktop_api::{ApiError, DesktopApi};
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::{Toaster, key_cap, spinner};

/// What `pending` holds while a conversation is being created.
const PENDING: &str = "conversation";

pub(super) const SHORTCUT: &str = "⌥⌘N";

impl NewTaskView {
    /// On the computer "Onde" shows.
    pub(crate) fn start_conversation(&mut self, cx: &mut Context<Self>) {
        self.converse(Some(self.place.clone()), cx);
    }

    /// ⌥⌘N away from this screen: this computer, whatever "Onde" was left
    /// on; a Mac that is only a screen sends it to its machine.
    pub(crate) fn start_conversation_anywhere(&mut self, cx: &mut Context<Self>) {
        self.converse(None, cx);
    }

    fn converse(&mut self, place: Option<Option<String>>, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.clone_note = None;
        self.pending = Some(PENDING.into());
        self.menu_open = false;
        let endpoint = self.endpoint.clone();
        let name = cx.t("newConversation.name").to_string();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let api = endpoint
                        .or_else(DesktopApi::load)
                        .ok_or(ApiError::DesktopClosed)?;
                    let place = place.unwrap_or_else(|| api.conversation_place());
                    api.start_conversation(place.as_deref(), &name, "")
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.pending = None;
                match result {
                    // It opens at once: that is the notice.
                    Ok(created) => cx.emit(NewTaskEvent::Created(created.workspace_id)),
                    Err(ApiError::DesktopClosed) => {
                        Toaster::error(cx.t("native.desktopClosed"), cx)
                    }
                    Err(error) => {
                        Toaster::error_with(cx.t("newConversation.failed"), error.to_string(), cx)
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn conversation_pending(&self) -> bool {
        self.pending.as_deref() == Some(PENDING)
    }
}

/// "ou converse sem projeto ⌥⌘N".
pub(super) fn link(view: &NewTaskView, cx: &mut Context<NewTaskView>) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let busy = view.busy();
    div()
        .mt(px(2.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .text_size(px(13.0))
        .line_height(px(19.0))
        .text_color(colors.muted_foreground)
        .child(cx.t("newTask.conversation.or"))
        .child(
            div()
                .id("new-task-conversation")
                .debug_selector(|| "new-task-conversation".into())
                .border_b_1()
                .border_color(colors.muted_foreground)
                .text_color(colors.foreground)
                .when(busy, |link| link.opacity(0.5))
                .when(!busy, |link| {
                    link.cursor_pointer()
                        .hover(move |style| style.border_color(colors.foreground))
                        .on_click(cx.listener(|view, _, _, cx| view.start_conversation(cx)))
                })
                .child(cx.t("newTask.conversation.link")),
        )
        .child(key_cap(SHORTCUT, cx))
        .into_any_element()
}

/// The menu's first row: "Sem projeto".
pub(super) fn menu_row(view: &NewTaskView, cx: &mut Context<NewTaskView>) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let busy = view.busy();
    let hover = colors.accent;
    div()
        .id("new-task-menu-conversation")
        .debug_selector(|| "new-task-menu-conversation".into())
        .flex()
        .items_center()
        .gap(px(10.0))
        .rounded(px(4.0))
        .px(px(8.0))
        .py(px(8.0))
        .when(busy, |row| row.opacity(0.5))
        .when(!busy, |row| {
            row.cursor_pointer()
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(|view, _, _, cx| view.start_conversation(cx)))
        })
        .child(crate::project::conversation_tile(24.0, cx))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.0))
                        .line_height(px(16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .child(cx.t("noProject.label")),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(10.0))
                        .line_height(px(14.0))
                        .text_color(colors.muted_foreground)
                        .child(cx.t("newTask.conversation.description")),
                ),
        )
        .child(if view.conversation_pending() {
            spinner("new-task-conversation-busy", 14.0).into_any_element()
        } else {
            div()
                .text_color(colors.muted_foreground)
                .child(key_cap(SHORTCUT, cx))
                .into_any_element()
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    use super::super::tests::open;
    use super::*;
    use crate::test_support::fake_desktop;

    const CREATED: &str = r#"{"workspaceId":"ws-1","setupReport":{"status":"pending","steps":[],"message":null},"setupHints":[]}"#;

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let bounds = cx.debug_bounds(selector).expect(selector);
        cx.simulate_click(bounds.center(), Modifiers::none());
        cx.run_until_parked();
    }

    /// Starts one by `selector`; the request that went out.
    fn started(
        cx: &mut TestAppContext,
        place: Option<&str>,
        selector: &'static str,
    ) -> (String, String) {
        let (port, server) = fake_desktop(CREATED.into());
        let (view, cx) = open(cx);
        let events = Rc::new(RefCell::new(Vec::new()));
        let seen = events.clone();
        view.update(cx, |view, cx| {
            cx.subscribe_self(move |_, event: &NewTaskEvent, _| {
                seen.borrow_mut().push(event.clone())
            })
            .detach();
            view.endpoint = Some(DesktopApi::new(port, "k"));
            view.place = place.map(str::to_string);
            view.menu_open = selector == "new-task-menu-conversation";
            cx.notify();
        });
        click(cx, selector);
        let request = server.join().unwrap();
        cx.run_until_parked();
        assert_eq!(*events.borrow(), vec![NewTaskEvent::Created("ws-1".into())]);
        view.read_with(cx, |view, _| assert!(!view.busy() && !view.menu_open));
        request
    }

    #[gpui::test]
    fn the_link_starts_one_on_this_computer(cx: &mut TestAppContext) {
        let (request, body) = started(cx, None, "new-task-conversation");
        assert_eq!(request, "POST /api/v1/conversations");
        assert!(body.contains(r#""name":"Nova conversa""#), "{body}");
    }

    #[gpui::test]
    fn the_menus_row_starts_one_where_onde_says(cx: &mut TestAppContext) {
        let (request, _) = started(cx, Some("m-1"), "new-task-menu-conversation");
        assert_eq!(request, "POST /api/v1/machines/m-1/conversations");
    }
}
