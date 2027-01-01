//! The header of a conversation without a project
//! (`docs/mockups/conversa-sem-projeto.html`, screen 2, local): its balloon,
//! its name and "Sem projeto"; the files, a terminal, the Browser and the
//! list's own menu. Nothing of Git.

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};

use crate::data::conversations::is_conversation;
use crate::data::session_list::can_resume;
use crate::i18n::Translate;
use crate::screens::conversation::{ConversationEvent, ConversationView};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, ItemStyle, Menu, MenuAlign, Tooltip};

impl ConversationView {
    /// The task on screen is a conversation without a project.
    pub(crate) fn without_project(&self) -> bool {
        self.data()
            .is_some_and(|data| is_conversation(data.project_id.as_deref()))
    }

    fn files_button(&self, cx: &mut Context<Self>) -> AnyElement {
        Button::new("header-files")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .muted()
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ConversationEvent::ToggleFiles)))
            .child(Icon::new("folder").size(16.0).stroke(1.8))
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::NORMAL)
                    .child(cx.t("noProject.files")),
            )
            .into_any_element()
    }

    fn conversation_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sidebar = self.sidebar.clone()?;
        let task_id = self.task_id()?.to_string();
        let more = cx.t("noProject.menu");
        let muted = cx.theme().colors.muted_foreground;
        Some(
            Menu::dropdown(
                "header-conversation-menu",
                move |open| {
                    let button = Button::new("header-conversation-more")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::IconSm)
                        .text_color(muted)
                        .child(Icon::new("ellipsis").size(16.0).stroke(1.8));
                    Tooltip::text("header-conversation-more-tip", button, more)
                        .enabled(!open)
                        .into_any_element()
                },
                move |_, cx| {
                    sidebar
                        .update(cx, |sidebar, cx| sidebar.conversation_entries(&task_id, cx))
                        .unwrap_or_default()
                },
            )
            .align(MenuAlign::End)
            .min_width(230.0)
            .item_style(ItemStyle {
                text_size: 13.0,
                gap: 8.0,
            })
            .into_any_element(),
        )
    }
}

pub(super) fn header(view: &ConversationView, cx: &mut Context<ConversationView>) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let title = view
        .data()
        .and_then(|data| data.workspace_name.clone())
        .unwrap_or_else(|| cx.t("newConversation.name").to_string());
    let title: gpui::SharedString = title.into();
    let resume = can_resume(view.shown_row()).then(|| view.resume_button(cx));
    div()
        .debug_selector(|| "conversation-header".into())
        .flex_shrink_0()
        .border_b_1()
        .border_color(colors.border.opacity(0.6))
        .bg(colors.background.opacity(0.95))
        .px(px(16.0))
        .py(px(8.0))
        .overflow_hidden()
        .child(
            div()
                .flex()
                .h(px(32.0))
                .min_w_0()
                .items_center()
                .gap(px(10.0))
                .child(crate::project::conversation_tile(24.0, cx))
                .child(
                    Tooltip::text(
                        "header-title-tip",
                        div()
                            .id("header-title")
                            .debug_selector(|| "header-title".into())
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.0))
                            .line_height(px(20.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.foreground)
                            .child(title.clone()),
                        title,
                    )
                    .shrink(),
                )
                .child(
                    div()
                        .debug_selector(|| "header-no-project".into())
                        .flex_shrink_0()
                        .text_size(px(12.0))
                        .text_color(colors.muted_foreground)
                        .child(cx.t("noProject.label")),
                )
                .child(
                    div()
                        .ml_auto()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(4.0))
                        .children(resume)
                        .children(view.side_pill(cx))
                        .child(view.files_button(cx))
                        .child(view.terminal_button(cx))
                        .child(view.browser_button(cx))
                        .children(view.conversation_menu(cx)),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use gpui::TestAppContext;

    use super::super::super::header_tests::{click, data, open};
    use crate::data::conversation::Conversation;

    #[gpui::test]
    fn it_has_the_files_a_terminal_and_the_browser_and_nothing_of_git(cx: &mut TestAppContext) {
        let (view, cx, events, _server) = open(cx, vec![]);
        view.update(cx, |view, cx| {
            let long = "Uma conversa com um nome bem comprido que não cabe no cabeçalho".repeat(4);
            view.apply(
                Rc::new(Conversation {
                    project_id: Some("dcc-conversation-1".into()),
                    workspace_name: Some(long),
                    ..data()
                }),
                cx,
            );
        });
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        for button in ["header-files", "header-terminal", "header-browser"] {
            click(cx, button);
        }
        assert_eq!(events.borrow().as_slice(), ["files", "terminal", "browser"]);
        for gone in ["header-editor", "header-device", "header-history"] {
            assert!(cx.debug_bounds(gone).is_none(), "{gone}");
        }
        let header = cx.debug_bounds("conversation-header").unwrap();
        assert_eq!(
            header.size.height,
            gpui::px(super::super::HEIGHT),
            "as tall as a task's"
        );
        let (title, label, files) = (
            cx.debug_bounds("header-title").unwrap(),
            cx.debug_bounds("header-no-project").unwrap(),
            cx.debug_bounds("header-files").unwrap(),
        );
        assert!(title.right() <= label.left(), "a long name ends in …");
        assert!(label.right() <= files.left());
    }
}
