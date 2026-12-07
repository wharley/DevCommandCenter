//! "Responder" end to end: a passage of the agent's answer, picked from
//! the selection's bar, waits at the top of the field as a reply to the
//! agent and goes out quoted ahead of the person's words.

use std::rc::Rc;

use dcc_core::domain::timeline::Role;
use gpui::{Modifiers, TestAppContext, point, px};

use super::tests::{history, open_view};
use crate::screens::composer::reply::{Quote, ReplyTo};

#[gpui::test]
fn a_passage_of_the_answer_becomes_a_reply_to_the_agent(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    view.update(cx, |view, cx| {
        view.task_id = Some("task".into());
        view.loading = false;
        view.apply(Rc::new(history(false)), cx);
    });
    cx.run_until_parked();
    let answer = view.read_with(cx, |view, _| {
        let rows = &view.data.as_ref().expect("data").rows;
        let row = rows
            .iter()
            .find(|row| row.role == Role::Assistant && row.content.contains("Feito"))
            .expect("the answer");
        row.id.clone()
    });
    // A selection made in the answer offers its bar where the mouse came up.
    view.update(cx, |view, cx| {
        assert!(view.selection.select_all_in(&answer));
        view.offer_selection_bar(point(px(200.0), px(120.0)));
        cx.notify();
    });
    cx.run_until_parked();
    let reply = cx
        .debug_bounds("conversation-reply-selection")
        .expect("Responder in the bar");
    assert!(cx.debug_bounds("conversation-ask-aside").is_some());
    cx.simulate_click(reply.center(), Modifiers::none());
    cx.run_until_parked();

    let composer = view.read_with(cx, |view, _| view.composer.clone());
    composer.read_with(cx, |composer, _| match &composer.quote {
        Some(Quote::Reply { text, to }) => {
            assert!(text.starts_with("Feito"), "{text}");
            // The name the answer shows over it: its model.
            let shown = crate::project::model_label("gpt-5.1-codex");
            assert_eq!(*to, ReplyTo::Agent(shown));
        }
        other => panic!("a reply: {other:?}"),
    });
    view.read_with(cx, |view, _| {
        assert!(view.selection.is_empty(), "the selection is spent");
        assert!(view.selection_bar.is_none());
    });
    assert!(cx.debug_bounds("composer-quote").is_some());
    let sent = composer.read_with(cx, |composer, cx| {
        composer.with_quote("Cobre o caso sem cupom.".into(), cx)
    });
    let label = format!(
        "> **Respondendo a {}:** Feito\n",
        crate::project::model_label("gpt-5.1-codex")
    );
    assert!(sent.starts_with(&label), "{sent}");
    assert!(sent.ends_with("\n\nCobre o caso sem cupom."), "{sent}");

    // ✕ takes it away.
    let clear = cx.debug_bounds("composer-quote-clear").expect("✕");
    cx.simulate_click(clear.center(), Modifiers::none());
    cx.run_until_parked();
    composer.read_with(cx, |composer, _| assert!(composer.quote.is_none()));
}

#[gpui::test]
fn a_passage_of_the_persons_own_message_replies_to_them(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    view.update(cx, |view, cx| {
        view.task_id = Some("task".into());
        view.loading = false;
        view.apply(Rc::new(history(false)), cx);
    });
    cx.run_until_parked();
    let prompt = view.read_with(cx, |view, _| {
        let rows = &view.data.as_ref().expect("data").rows;
        rows.iter()
            .find(|row| row.role == Role::User && row.content.contains("Agora rode"))
            .expect("the prompt")
            .id
            .clone()
    });
    view.update_in(cx, |view, window, cx| {
        assert!(view.selection.select_all_in(&prompt));
        view.reply_selection(window, cx);
    });
    let composer = view.read_with(cx, |view, _| view.composer.clone());
    composer.read_with(cx, |composer, cx| {
        assert!(matches!(
            &composer.quote,
            Some(Quote::Reply {
                to: ReplyTo::You,
                ..
            })
        ));
        let sent = composer.with_quote("e os de integração".into(), cx);
        assert!(
            sent.starts_with("> **Retomando minha mensagem:** Agora rode"),
            "{sent}"
        );
    });
}
