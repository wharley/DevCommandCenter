use super::*;

fn keys(acts: &[Act]) -> Vec<String> {
    acts.iter()
        .map(|act| match act {
            Act::Key { key, .. } => key.clone(),
            Act::Text { text } => format!("«{text}»"),
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn a_phone_only_taps_scrolls_types_and_chooses() {
    let read = |value: Value| serde_json::from_value::<Touch>(value);
    assert_eq!(
        read(json!({ "type": "tap", "x": 10.5, "y": 20 })).unwrap(),
        Touch::Tap { x: 10.5, y: 20.0 }
    );
    assert!(read(json!({ "type": "key", "key": "Backspace" })).is_ok());
    // What another DCC's panel may do and a phone may not.
    for other in [
        json!({ "type": "evaluate", "script": "document.cookie" }),
        json!({ "type": "navigate", "url": "https://outro.test" }),
        json!({ "type": "resize", "width": 10, "height": 10 }),
        json!({ "type": "copy" }),
        json!({ "type": "key", "key": "F12" }),
    ] {
        assert!(read(other.clone()).is_err(), "{other}");
    }
    assert!(!fits(&vec![Touch::Key { key: Key::Tab }; MAX_TOUCHES + 1]));
    assert!(!fits(&[Touch::Text { text: "a".repeat(MAX_TEXT + 1) }]));
}

#[test]
fn a_tap_is_a_whole_click_where_it_landed() {
    let acts = acts(vec![Touch::Tap { x: 3.0, y: 4.0 }]);
    let said: Vec<_> = acts
        .iter()
        .map(|act| match act {
            Act::Mouse { action, x, y, button, .. } => {
                assert_eq!((*x, *y), (3.0, 4.0));
                (action.as_str(), button.as_deref().unwrap())
            }
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(said, [("move", "none"), ("down", "left"), ("up", "left")]);
}

#[test]
fn typing_goes_key_by_key_and_what_no_key_makes_goes_whole() {
    let said = |text: &str| {
        let mut acts = Vec::new();
        typed(text, &mut acts);
        keys(&acts)
    };
    assert_eq!(said("a1 @"), ["a", "1", " ", "@"]);
    assert_eq!(said("João"), ["J", "o", "«ã»", "o"]);
    assert_eq!(said("ok\n"), ["o", "k", "Enter"]);
    let paste = "x".repeat(TYPED + 1);
    assert_eq!(said(&paste), [format!("«{paste}»")]);
    assert!(said("").is_empty());
}

#[test]
fn the_address_leaves_out_what_a_query_may_carry() {
    assert_eq!(
        address("https://loja.test/entrar/?token=abc#x"),
        ("loja.test/entrar".into(), true)
    );
    assert_eq!(
        address("http://localhost:3000/"),
        ("localhost:3000".into(), false)
    );
    assert_eq!(address("about:blank"), (String::new(), false));
}

#[test]
fn a_picture_goes_once_and_news_go_without_it() {
    let mut shown = Shown {
        rev: 1,
        picture_rev: 1,
        picture: Some(Arc::new(json!({ "data": "a", "width": 390, "height": 600 }))),
        ..Default::default()
    };
    assert_eq!(told(&shown, 0)["picture"]["data"], "a");
    let page = json!({ "url": "https://loja.test/x", "loading": true });
    assert!(happened(&mut shown, "page", &page));
    assert!(!happened(&mut shown, "page", &page), "nothing new");
    let answer = told(&shown, 1);
    assert_eq!((answer["rev"].as_u64(), answer["loading"].as_bool()), (Some(2), Some(true)));
    assert!(answer.get("picture").is_none());
    // Someone who has none yet gets it all the same.
    assert!(told(&shown, 0)["picture"].is_object());
    assert!(happened(&mut shown, "closed", &json!({})));
    assert!(shown.closed);
}

#[tokio::test]
async fn a_page_shows_only_while_its_test_waits_for_the_person() {
    use crate::test_runs::LiveRun;
    use dcc_core::domain::{session::TurnId, test_run::TestRun};
    let id = "test-aaaabbbbccccddddaaaabbbbccccdddd";
    let session = "test-page-session";
    let look = || look("w", session, id, 0, "a", (390, 600));
    assert_eq!(look().await, Err(Gone::NotWaiting), "no such test");
    test_runs().begin(LiveRun {
        session_id: session.into(),
        turn_id: TurnId("t".into()),
        project_id: "p".into(),
        run: TestRun {
            id: id.into(),
            phase: TestRunPhase::Running,
            phone_page: true,
            ..Default::default()
        },
        opened: true,
        stop: Arc::new(|| {}),
        app: None,
        recording: None,
        taken_over: false,
        refused: Vec::new(),
        deploy_origins: Vec::new(),
        origins: Vec::new(),
        waiting_since: None,
    });
    let tap = || touch(session, id, vec![Touch::Tap { x: 1.0, y: 1.0 }]);
    assert_eq!(look().await, Err(Gone::NotWaiting), "the agent is using it");
    assert_eq!(tap().await, Err(Gone::NotWaiting));
    let set = |phase, code, phone_page| {
        test_runs().change(id, |live| {
            live.run.phase = phase;
            live.run.code = code;
            live.run.phone_page = phone_page;
        });
    };
    set(TestRunPhase::NeedsPerson, TestCode::None, false);
    assert_eq!(look().await, Err(Gone::NotWaiting), "it is on the person's computer");
    set(TestRunPhase::NeedsPerson, TestCode::Typing, true);
    assert_eq!(look().await, Err(Gone::NotWaiting), "DCC is typing a code");
    set(TestRunPhase::NeedsPerson, TestCode::None, true);
    // Waiting; no browser runs in this test, so there is no page to show.
    assert_eq!(look().await, Err(Gone::Closed));
    assert_eq!(tap().await, Err(Gone::Closed), "nothing is shown to touch");
    assert!(!waits(id, "another-session"));
    assert!(!is_seen(id).await);
    test_runs().end(id);
    assert_eq!(look().await, Err(Gone::NotWaiting));
}
