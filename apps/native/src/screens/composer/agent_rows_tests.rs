//! `@` in a task's field: the team above the files, a pick that writes
//! "@Nome" in the agent's color, and nothing else sent with it.

use gpui::TestAppContext;

use super::ComposerSession;
use super::mentions::MenuItem;
use super::tests::{open, session};
use crate::data::team::{Team, member_for_tests};

#[gpui::test]
fn the_team_comes_first_and_a_pick_writes_the_name(cx: &mut TestAppContext) {
    use std::sync::Arc;
    use std::time::Instant;

    use super::mentions::FileList;
    let (composer, cx) = open(cx);
    cx.update(|_, cx| {
        cx.set_global(Team(Arc::new(vec![
            member_for_tests("a1", "Backend Checkout", "blue", "APIs do Checkout"),
            member_for_tests("a2", "Frontend Checkout", "pink", "Telas"),
        ])))
    });
    composer.update_in(cx, |composer, window, cx| {
        composer.files = Some(FileList {
            root: "/repo".into(),
            files: Arc::new(vec!["src/backend/webhooks.ts".into()]),
            read_at: Instant::now(),
        });
        composer.set_session(
            ComposerSession {
                workspace_path: Some("/repo".into()),
                ..session("a")
            },
            cx,
        );
        composer.focus(window, cx);
    });
    cx.simulate_input("confere com o @back");
    composer.read_with(cx, |composer, _| {
        let menu = composer.mention.as_ref().expect("the popup opened");
        assert_eq!(
            menu.options,
            vec![
                MenuItem::Agent("a1".into()),
                MenuItem::File("src/backend/webhooks.ts".into())
            ]
        );
    });
    cx.simulate_keystrokes("enter");
    cx.simulate_input("e os webhooks");
    composer.read_with(cx, |composer, cx| {
        assert!(composer.mention.is_none());
        // The task's agent reads the plain name; only the field tints it.
        assert_eq!(
            composer.prompt(cx),
            "confere com o @Backend Checkout e os webhooks"
        );
        let input = composer.input.read(cx);
        assert_eq!(input.tints().len(), 1);
        assert_eq!(input.tints()[0].0, 14..31);
        assert!(input.chips().is_empty());
    });
}
