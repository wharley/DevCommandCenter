//! One conversation open in the main window and in a floating one: the
//! unsent words are the same in both.

use gpui::TestAppContext;

use super::tests::{open, session};

#[gpui::test]
fn what_is_written_in_one_window_shows_in_the_other(cx: &mut TestAppContext) {
    let (here, cx) = open(cx);
    let (there, cx) = open(cx);
    let drafts = here.read_with(cx, |composer, _| composer.drafts.clone());
    for composer in [&here, &there] {
        composer.update(cx, |composer, cx| {
            composer.drafts = drafts.clone();
            composer.set_session(session("a"), cx);
        });
    }
    let write = |text: &str, cx: &mut gpui::VisualTestContext| {
        here.update(cx, |composer, cx| {
            composer
                .input
                .update(cx, |input, cx| input.set_text(text, cx))
        });
        cx.run_until_parked();
        let shown = here.read_with(cx, |composer, cx| {
            composer.input.read(cx).text().to_string()
        });
        assert_eq!(shown, text, "nothing comes back over the typing");
        there.read_with(cx, |composer, cx| composer.prompt(cx))
    };
    assert_eq!(write("olha o ", cx), "olha o");
    // Half a mention reads as one there; here it is still being typed.
    assert!(write("olha o @REA", cx).starts_with("olha o @REA"));
    assert_eq!(write("olha", cx), "olha");
    // Sent from there: the words go from here too.
    there.update(cx, |composer, cx| drop(composer.take_field(cx)));
    cx.run_until_parked();
    here.read_with(cx, |composer, cx| assert_eq!(composer.prompt(cx), ""));
    // Another conversation keeps its own.
    there.update(cx, |composer, cx| composer.set_session(session("b"), cx));
    write("só daqui", cx);
    there.read_with(cx, |composer, cx| assert_eq!(composer.prompt(cx), ""));
}
