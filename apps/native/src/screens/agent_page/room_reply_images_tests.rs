//! An answer's pictures: under the bubble, out of its words, opening in
//! the room's viewer; one that does not load keeps its link.

use gpui::{Modifiers, TestAppContext};

use super::room_list_tests::room_with_lines;
use crate::data::agents::AgentState;
use crate::data::team_room::{RoomLine, Speaker};

fn line(index: usize, speaker: Speaker, text: &str) -> RoomLine {
    RoomLine {
        key: format!("l-{index}"),
        agent_id: "dev".into(),
        session_id: "s-geral".into(),
        speaker,
        text: text.into(),
        at: format!("2026-11-10T10:0{index}:00Z"),
        receipt: None,
        tasks: Vec::new(),
        steps: Default::default(),
    }
}

#[gpui::test]
fn an_answers_pictures_show_under_it_and_open_in_the_viewer(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let shot = dir.path().join("depois.png");
    image::RgbaImage::new(40, 20).save(&shot).unwrap();
    let answer = format!(
        "O rodapé cobria o botão.\n\n[Antes](/tmp/dcc-nao-existe-antes.png) · ![Depois]({})",
        shot.display()
    );
    let (_page, room, cx) = room_with_lines(
        cx,
        vec![
            line(0, Speaker::Person, "mostra como ficou"),
            line(1, Speaker::Agent, &answer),
        ],
        AgentState::Idle,
    );
    cx.run_until_parked();
    assert!(cx.debug_bounds("room-l-1-reply-image-0").is_some());
    assert!(cx.debug_bounds("room-l-1-reply-image-1").is_some());
    room.read_with(cx, |room, _| {
        let images = room.markdown.borrow().images("l-1");
        assert_eq!(images.len(), 2);
        assert_eq!(images[1].label, "Depois");
        // The words no longer carry the pictures.
        let names = crate::data::agent_mentions::MentionNames::default();
        let blocks = room.markdown.borrow_mut().get("l-1", &answer, &names);
        let words = format!("{blocks:?}");
        assert!(words.contains("O rodapé cobria o botão."));
        assert!(!words.contains(".png"), "{words}");
    });

    assert!(cx.debug_bounds("room-image-viewer").is_none());
    let tile = cx.debug_bounds("room-l-1-reply-image-1").unwrap();
    cx.simulate_click(tile.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("room-image-viewer").is_some());
    room.read_with(cx, |room, _| {
        assert_eq!(
            room.image_open.as_ref().map(|image| image.src.clone()),
            Some(shot.display().to_string())
        );
    });
}
