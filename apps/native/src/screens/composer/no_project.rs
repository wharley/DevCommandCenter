//! Over the composer of a conversation without a project, where a task has
//! its branch and project under it: "Sem projeto · Este computador".

use gpui::{AnyElement, Context, div, prelude::*, px};

use super::Composer;
use crate::data::conversations::is_conversation;
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::Icon;

impl Composer {
    pub(crate) fn without_project(&self) -> bool {
        is_conversation(self.session.project_id.as_deref())
    }
}

pub(super) fn context_line(composer: &Composer, cx: &mut Context<Composer>) -> Option<AnyElement> {
    if !composer.without_project() {
        return None;
    }
    let place = composer
        .session
        .workspace_path
        .as_deref()
        .and_then(crate::data::machine_places::of_path)
        .map(|(_, place)| place);
    let (computer, name): (&'static str, gpui::SharedString) = match place {
        Some(place) if place.connected => ("server", place.name.into()),
        Some(place) => ("server-off", place.name.into()),
        None => ("laptop", cx.t("noProject.here")),
    };
    let icon = |name: &'static str| Icon::new(name).size(14.0).stroke(1.8);
    Some(
        div()
            .debug_selector(|| "composer-no-project".into())
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(6.0))
            .pb(px(8.0))
            .text_size(px(12.0))
            .line_height(px(17.0))
            .text_color(cx.theme().colors.muted_foreground)
            .child(icon("message-circle"))
            .child(div().flex_shrink_0().child(cx.t("noProject.label")))
            .child("·")
            .child(icon(computer))
            .child(div().min_w_0().truncate().child(name))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::super::ComposerSession;
    use super::super::tests::{open, with_catalog};
    use crate::data::conversation::ThreadStart;
    use crate::test_support::fake_desktop_answers;

    #[gpui::test]
    fn its_folder_is_named_before_the_agent_starts_in_it(cx: &mut TestAppContext) {
        let (port, server) = fake_desktop_answers(vec![
            (200, "{}".into()),
            (200, r#"{"session":{"id":"s-new"}}"#.into()),
            (200, "{}".into()),
            (200, r#"{"applied":true}"#.into()),
        ]);
        let (composer, cx) = open(cx);
        composer.update_in(cx, |composer, window, cx| {
            with_catalog(composer, port);
            composer.set_session(
                ComposerSession {
                    task_id: Some("ws-1".into()),
                    project_id: Some("dcc-conversation-1".into()),
                    start: Some(ThreadStart {
                        workspace_id: "ws-1".into(),
                        project_id: "dcc-conversation-1".into(),
                        additional_workspace_ids: vec![],
                        name: None,
                        auto_named: true,
                    }),
                    ..ComposerSession::default()
                },
                cx,
            );
            assert_eq!(
                composer.placeholder_key(false),
                "composer.placeholder.conversation"
            );
            composer.focus(window, cx);
        });
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert!(cx.debug_bounds("composer-no-project").is_some());

        cx.simulate_input("Monte uma planilha de custos");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let calls = server.join().unwrap();
        assert_eq!(calls[0].0, "POST /api/v1/conversations/ws-1/folder");
        assert!(calls[0].1.contains("Monte uma planilha de custos"));
        assert_eq!(calls[1].0, "POST /api/v1/sessions/start");
        assert_eq!(calls[2].0, "POST /api/v1/sessions/s-new/turns");
        assert_eq!(calls[3].0, "POST /api/v1/sessions/s-new/task-title");
    }
}
