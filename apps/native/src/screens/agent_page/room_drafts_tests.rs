//! A draft per conversation, headlessly: what was left in the team's field,
//! a chip with it, is there again after the agent's own "Conversa", whose
//! field starts empty and keeps its own.

use gpui::TestAppContext;

use super::room_list_tests::room_with_lines;
use crate::data::agents::AgentState;
use crate::ui::text_area::Chip;

#[gpui::test]
fn each_conversation_keeps_its_own_draft(cx: &mut TestAppContext) {
    let (page, room, cx) = room_with_lines(cx, Vec::new(), AgentState::Idle);
    let field = |cx: &mut gpui::VisualTestContext| {
        room.update(cx, |room, cx| {
            let input = room.input.read(cx);
            let chips: Vec<Chip> = input.chips().into_iter().map(|(_, chip)| chip).collect();
            (input.text().replace(crate::ui::text_area::CHIP, ""), chips)
        })
    };
    room.update(cx, |room, cx| {
        room.input.update(cx, |area, cx| {
            area.set_text("olha o log ", cx);
            area.insert_chip(Chip::File("src/cache.rs".into()), None, cx);
        });
    });

    // The agent's own "Conversa" starts empty and keeps its own.
    page.update(cx, |page, cx| page.show_conversation("dev".into(), cx));
    cx.run_until_parked();
    assert!(room.update(cx, |room, _| room.focus.is_some()));
    assert_eq!(field(cx), (String::new(), Vec::new()));
    room.update(cx, |room, cx| {
        room.input
            .update(cx, |area, cx| area.set_text("só pro Dev", cx));
    });

    // The team's comes back, chip and all.
    page.update(cx, |page, cx| page.open_room(None, cx));
    cx.run_until_parked();
    assert_eq!(
        field(cx),
        (
            "olha o log ".to_string(),
            vec![Chip::File("src/cache.rs".into())]
        )
    );
    page.update(cx, |page, cx| page.show_conversation("dev".into(), cx));
    cx.run_until_parked();
    assert_eq!(field(cx).0, "só pro Dev");

    // Sent, the conversation keeps nothing.
    room.update(cx, |room, cx| {
        room.input.update(cx, |area, cx| area.set_text("", cx));
    });
    page.update(cx, |page, cx| page.open_room(None, cx));
    cx.run_until_parked();
    page.update(cx, |page, cx| page.show_conversation("dev".into(), cx));
    cx.run_until_parked();
    assert_eq!(field(cx).0, "");
}
