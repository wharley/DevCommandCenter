//! The floating conversation against a fake desktop: answering a permission
//! by key and by click, what the keys do while something is written, the
//! header with long names, and what it hands to the main window.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, WindowAppearance, px, size};

use super::{FloatChat, FloatChatEvent, HEIGHT, Seed, WIDTH};
use crate::data::conversation::Conversation;
use crate::data::desktop_api::DesktopApi;
use crate::data::quick_composer::{Launch, Request};
use crate::screens::conversation::tests::history;
use crate::theme::{Theme, ThemePreference};

type Events = Rc<RefCell<Vec<FloatChatEvent>>>;

fn seed() -> Seed {
    Seed {
        task: "task".into(),
        session: Some("s1".into()),
        machine: Some("m-float".into()),
        title: "Botão de pagar some no Safari com cupom aplicado no checkout novo".into(),
        project: "integracao-trevofy-pagamentos-recorrentes".into(),
        prompt: Some("Corrige o botão".into()),
        ..Seed::default()
    }
}

fn open(cx: &mut TestAppContext) -> (Entity<FloatChat>, Events, &mut VisualTestContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        crate::ui::text_area::bind_keys(cx);
        crate::ui::text_input::bind_keys(cx);
    });
    let (chat, cx) = cx.add_window_view(|window, cx| FloatChat::new(seed(), window, cx));
    cx.simulate_resize(size(px(WIDTH), px(HEIGHT)));
    let events = Events::default();
    let seen = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&chat, move |_, event: &FloatChatEvent, _| {
            seen.borrow_mut().push(event.clone())
        })
        .detach()
    });
    (chat, events, cx)
}

fn show(chat: &Entity<FloatChat>, data: Conversation, cx: &mut VisualTestContext) {
    let conversation = chat.read_with(cx, |chat, _| chat.conversation.clone());
    conversation.update(cx, |view, cx| view.show_loaded(data, cx));
    cx.run_until_parked();
}

fn answer_at(chat: &Entity<FloatChat>, port: u16, cx: &mut VisualTestContext) {
    let conversation = chat.read_with(cx, |chat, _| chat.conversation.clone());
    conversation.update(cx, |view, _| {
        view.requests.endpoint = Some(DesktopApi::new(port, "k"))
    });
}

fn click(selector: &'static str, cx: &mut VisualTestContext) {
    let bounds = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

/// One question left out: only the permission waits.
fn permission_only() -> Conversation {
    use dcc_core::domain::timeline::Annotation;
    let mut data = history(true);
    data.waiting = true;
    for row in std::sync::Arc::make_mut(&mut data.rows) {
        row.annotations
            .retain(|annotation| !matches!(annotation, Annotation::UserInput { .. }));
    }
    data
}

#[gpui::test]
fn it_opens_on_the_prompt_and_turns_into_the_conversation(cx: &mut TestAppContext) {
    let (chat, _, cx) = open(cx);
    cx.run_until_parked();
    assert!(cx.debug_bounds("float-opening").is_some());
    show(&chat, history(false), cx);
    assert!(cx.debug_bounds("float-opening").is_none());
    assert!(cx.debug_bounds("float-prompt").is_some());
    // Long names give way: both buttons stay whole inside the card.
    let card = cx.debug_bounds("float-card").unwrap();
    let title = cx.debug_bounds("float-title").unwrap();
    let main = cx.debug_bounds("float-open-main").unwrap();
    let close = cx.debug_bounds("float-close").unwrap();
    assert!(title.right() <= main.left());
    assert!(main.right() <= close.left() && close.right() <= card.right());
    let composer = cx.debug_bounds("float-composer").unwrap();
    assert!(composer.bottom() <= card.bottom());
}

#[gpui::test]
fn cmd_enter_allows_only_with_nothing_written(cx: &mut TestAppContext) {
    let (port, desktop) = crate::test_support::fake_desktop("{}".into());
    let (chat, _, cx) = open(cx);
    show(&chat, permission_only(), cx);
    answer_at(&chat, port, cx);
    chat.update_in(cx, |chat, window, cx| chat.focus(window, cx));
    cx.simulate_input("espera");
    // Stop and send both fit beside the model.
    let card = cx.debug_bounds("float-composer").unwrap();
    let (stop, send) = (
        cx.debug_bounds("float-stop").unwrap(),
        cx.debug_bounds("quick-send").unwrap(),
    );
    assert!(stop.right() <= send.left() && send.right() <= card.right());
    chat.update(cx, |chat, cx| {
        assert!(!chat.allow(cx), "the key is the message's");
        let composer = chat.conversation.read(cx).composer.clone();
        composer.update(cx, |composer, cx| composer.clear_quick(cx));
    });
    cx.simulate_keystrokes("cmd-enter");
    while !desktop.is_finished() {
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let (request, body) = desktop.join().unwrap();
    assert!(request.starts_with("POST "), "{request}");
    assert!(body.contains("allow"), "{body}");
}

#[gpui::test]
fn refusing_by_click_answers_that_request(cx: &mut TestAppContext) {
    let (port, desktop) = crate::test_support::fake_desktop("{}".into());
    let (chat, _, cx) = open(cx);
    show(&chat, permission_only(), cx);
    answer_at(&chat, port, cx);
    assert!(cx.debug_bounds("float-allow").is_some());
    click("float-deny", cx);
    while !desktop.is_finished() {
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let (_, body) = desktop.join().unwrap();
    assert!(body.contains("deny") || body.contains("false"), "{body}");
}

#[gpui::test]
fn it_hands_over_to_the_main_window_and_closes_by_key(cx: &mut TestAppContext) {
    let (chat, events, cx) = open(cx);
    let mut settled = history(false);
    let rows = std::sync::Arc::make_mut(&mut settled.rows);
    rows.truncate(2);
    show(&chat, settled, cx);
    click("float-see-changes", cx);
    click("float-open-main", cx);
    chat.update_in(cx, |chat, window, cx| chat.focus(window, cx));
    cx.simulate_keystrokes("escape");
    assert_eq!(
        *events.borrow(),
        [
            FloatChatEvent::OpenMain { changes: true },
            FloatChatEvent::OpenMain { changes: false },
            FloatChatEvent::Close,
        ]
    );
    let session = chat.read_with(cx, |chat, cx| chat.shown_session(cx));
    assert_eq!(session.as_deref(), Some("s1"));
}

#[gpui::test]
fn its_window_is_watched_with_the_dcc_in_the_back(cx: &mut TestAppContext) {
    use crate::data::foreground::{Foreground, floating_task, is_watched};
    let (_chat, _, cx) = open(cx);
    cx.update(|window, cx| {
        cx.set_global(Foreground(false));
        assert!(is_watched(window, cx));
        assert_eq!(floating_task(window, cx).as_deref(), Some("task"));
    });
}

#[test]
fn a_launch_seeds_the_conversation() {
    let mut request = Request {
        machine: Some("m1".into()),
        provider_id: "codex".into(),
        model_id: "gpt".into(),
        ..Request::default()
    };
    request.turn.raw_prompt = "Corrige o botão\ne roda os testes".into();
    let launch = Launch {
        workspace_id: Some("w".into()),
        session_id: Some("s".into()),
        ..Launch::new(request)
    };
    assert_eq!(
        Seed::of(&launch, "Loja".into()),
        Seed {
            task: "w".into(),
            session: Some("s".into()),
            machine: Some("m1".into()),
            title: "Corrige o botão".into(),
            project: "Loja".into(),
            provider: Some("codex".into()),
            model: Some("gpt".into()),
            prompt: Some("Corrige o botão\ne roda os testes".into()),
        }
    );
}
