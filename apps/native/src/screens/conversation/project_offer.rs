//! "Isto já tem código" (`docs/mockups/conversa-sem-projeto.html`, screen 2,
//! local): once a turn leaves code in a conversation's folder, it is offered,
//! one time, to become a project. Going on talking is an answer too.

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};

use super::ConversationView;
use crate::data::desktop_api::DesktopApi;
use crate::data::task_place::TaskPlace;
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon};

#[derive(Default)]
pub(super) struct ProjectOffer {
    /// The reading the folder was last looked at for: task and last event.
    asked: Option<(String, u64)>,
    /// The conversation it shows in.
    shown: Option<String>,
}

impl ConversationView {
    fn offer_shows(&self) -> bool {
        self.without_project()
            && self.project_offer.shown.is_some()
            && self.project_offer.shown.as_deref() == self.task_id()
    }

    /// Looks at the folder once each time the agent stops.
    pub(super) fn follow_project_offer(&mut self, cx: &mut Context<Self>) {
        let shown = self.project_offer.shown.is_some();
        let Some(data) = self.data.clone().filter(|_| self.without_project()) else {
            if shown {
                self.project_offer.shown = None;
                self.end_changed(cx);
            }
            return;
        };
        if data.running {
            if self.offer_shows() {
                self.answer_offer(cx);
            }
            return;
        }
        let now = (data.task_id.clone(), data.last_sequence as u64);
        if data.session_id.is_none() || self.project_offer.asked.as_ref() == Some(&now) {
            return;
        }
        self.project_offer.asked = Some(now.clone());
        let api = self.requests.endpoint.clone();
        cx.spawn(async move |this, cx| {
            let task = now.0.clone();
            let offered = cx
                .background_executor()
                .spawn(async move {
                    api_for(api, &task)
                        .and_then(|api| api.conversation_folder(&task).ok())
                        .is_some_and(|folder| folder.offer_project)
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                // Something else was read meanwhile.
                if view.project_offer.asked.as_ref() != Some(&now) {
                    return;
                }
                let shown = offered.then_some(now.0);
                if view.project_offer.shown != shown {
                    view.project_offer.shown = shown;
                    view.end_changed(cx);
                }
            });
        })
        .detach();
    }

    fn answer_offer(&mut self, cx: &mut Context<Self>) {
        let Some(task) = self.project_offer.shown.take() else {
            return;
        };
        self.end_changed(cx);
        let api = self.requests.endpoint.clone();
        cx.background_executor()
            .spawn(async move {
                if let Some(api) = api_for(api, &task)
                    && let Err(error) = api.answer_project_offer(&task)
                {
                    eprintln!("[dcc-native] project offer not put away: {error}");
                }
            })
            .detach();
    }
}

fn api_for(endpoint: Option<DesktopApi>, task: &str) -> Option<DesktopApi> {
    endpoint.or_else(|| TaskPlace::api_of_task(task).ok())
}

pub(super) fn project_offer(
    view: &ConversationView,
    cx: &mut Context<ConversationView>,
) -> Option<AnyElement> {
    if !view.offer_shows() {
        return None;
    }
    let colors = cx.theme().colors.clone();
    Some(
        div()
            .px(px(16.0))
            .pb(px(16.0))
            .child(
                div()
                    .debug_selector(|| "project-offer".into())
                    .w_full()
                    .max_w(px(672.0))
                    .mx_auto()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .pl(px(14.0))
                    .pr(px(12.0))
                    .py(px(11.0))
                    .rounded(px(12.0))
                    .border_1()
                    .border_color(colors.border)
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .size(px(30.0))
                            .items_center()
                            .justify_center()
                            .rounded(px(7.0))
                            .bg(colors.muted)
                            .text_color(colors.muted_foreground)
                            .child(Icon::new("folder-git-2").size(16.0).stroke(1.8)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(13.0))
                                    .line_height(px(18.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(colors.foreground)
                                    .child(cx.t("noProject.offerTitle")),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .line_height(px(17.0))
                                    .text_color(colors.muted_foreground)
                                    .child(cx.t("noProject.offerDescription")),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .debug_selector(|| "project-offer-later".into())
                            .child(
                                Button::new("project-offer-later")
                                    .variant(ButtonVariant::Outline)
                                    .size(ButtonSize::Sm)
                                    .child(cx.t("noProject.offerLater"))
                                    .on_click(cx.listener(|view, _, _, cx| view.answer_offer(cx))),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .debug_selector(|| "project-offer-make".into())
                            .child(
                                Button::new("project-offer-make")
                                    .size(ButtonSize::Sm)
                                    .child(cx.t("noProject.projectTitle"))
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        let (Some(sidebar), Some(task)) =
                                            (view.sidebar.clone(), view.task_id.clone())
                                        else {
                                            return;
                                        };
                                        let _ = sidebar.update(cx, |sidebar, cx| {
                                            sidebar.open_make_project(&task, window, cx)
                                        });
                                    })),
                            ),
                    ),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext, WindowAppearance, px, size};

    use super::*;
    use crate::data::conversation::Conversation;
    use crate::test_support::fake_desktop_answers;
    use crate::theme::{Theme, ThemePreference};

    fn read(sequence: i64, running: bool, project: &str) -> Conversation {
        Conversation {
            task_id: "c".into(),
            session_id: Some("s".into()),
            project_id: Some(project.into()),
            last_sequence: sequence as _,
            running,
            rows: super::super::header_tests::rows_with(&["uma página"]),
            ..Conversation::default()
        }
    }

    #[gpui::test]
    fn it_is_offered_once_code_is_there_until_answered(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
            crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        });
        let folder = |offer: bool| {
            format!(r#"{{"projectId":"p","rootPath":"/r","files":1,"offerProject":{offer}}}"#)
        };
        let (port, server) = fake_desktop_answers(vec![
            (200, folder(false)),
            (200, folder(true)),
            (200, r#"{"answered":true}"#.into()),
        ]);
        let (view, cx) = cx.add_window_view(ConversationView::new);
        cx.simulate_resize(size(px(900.0), px(700.0)));
        let hidden = "dcc-conversation-1";
        let show = |data: Conversation, cx: &mut gpui::VisualTestContext| {
            view.update(cx, |view, cx| {
                view.requests.endpoint = Some(DesktopApi::new(port, "k"));
                view.task_id = Some("c".into());
                view.data = Some(std::rc::Rc::new(data));
                view.list.reset(3);
                view.follow_project_offer(cx);
            });
            cx.run_until_parked();
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
            cx.debug_bounds("project-offer").is_some()
        };
        assert!(!show(read(1, false, hidden), cx), "no code yet");
        assert!(!show(read(2, true, hidden), cx), "the agent works");
        assert!(show(read(3, false, hidden), cx));
        // Read again with nothing new: the folder is not looked at again.
        assert!(show(read(3, false, hidden), cx));
        let later = cx.debug_bounds("project-offer-later").unwrap();
        cx.simulate_click(later.center(), Modifiers::none());
        cx.run_until_parked();
        server.join().unwrap();
        assert!(!show(read(3, false, hidden), cx));
        assert!(!show(read(3, false, "a-project"), cx));
    }
}
