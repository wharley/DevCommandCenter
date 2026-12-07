//! Drawing on an image in the field, end to end: the pencil opens it, a box,
//! two numbers (one with a note) and a label are drawn, "Pronto" puts the
//! flattened copy where the image was and the numbers at the end of the
//! field; "Desfazer" and "Cancelar" leave the field as it was.

use gpui::{Modifiers, TestAppContext};

use super::marks::{Mark, Tool};
use crate::screens::composer::tests::{open, session};
use crate::ui::text_area::Chip;

fn shot(dir: &std::path::Path) -> String {
    let path = dir.join("dcc_img_shot.png");
    image::RgbImage::from_pixel(400, 240, image::Rgb([245, 245, 245]))
        .save(&path)
        .unwrap();
    path.to_string_lossy().to_string()
}

#[gpui::test]
fn the_pencil_draws_on_a_copy_and_the_numbers_become_a_list(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let original = shot(dir.path());
    let (composer, cx) = open(cx);
    composer.update_in(cx, |composer, window, cx| {
        composer.set_session(session("a"), cx);
        composer.focus(window, cx);
    });
    cx.run_until_parked();
    cx.simulate_input("olha o checkout ");
    composer.update(cx, |composer, cx| {
        composer.input.update(cx, |input, cx| {
            input.insert_chip(Chip::Image(original.clone()), None, cx)
        });
    });
    cx.run_until_parked();
    let offset = "olha o checkout ".len();
    let selector = |name: String| -> &'static str { Box::leak(name.into_boxed_str()) };
    let pencil = cx
        .debug_bounds(selector(format!("composer-image-annotate-{offset}")))
        .expect("the pencil");
    cx.simulate_click(pencil.center(), Modifiers::none());
    cx.run_until_parked();
    let editor = composer
        .read_with(cx, |composer, _| {
            composer.annotator.as_ref().map(|(e, _)| e.clone())
        })
        .expect("the editor opened");
    assert!(cx.debug_bounds("annotate-image").is_some());

    // "Caixa", picked with its key, then dragged.
    cx.simulate_keystrokes("b");
    editor.update_in(cx, |editor, window, cx| {
        assert_eq!(editor.tool(), Tool::Box);
        editor.press_at((40.0, 40.0), window, cx);
        editor.drag_to((200.0, 100.0), cx);
        editor.release(cx);
        editor.pick(Tool::Number, window, cx);
        editor.press_at((220.0, 70.0), window, cx);
        editor.write_note(1, "o campo volta vazio", cx);
        editor.press_at((300.0, 30.0), window, cx);
        editor.pick(Tool::Text, window, cx);
        editor.press_at((40.0, 150.0), window, cx);
        editor.type_label("sumiu", cx);
        // A tiny drag is no mark.
        editor.pick(Tool::Arrow, window, cx);
        editor.press_at((10.0, 10.0), window, cx);
        editor.drag_to((11.0, 11.0), cx);
        editor.release(cx);
    });
    cx.run_until_parked();
    editor.read_with(cx, |editor, _| {
        let kinds: Vec<&str> = editor
            .marks()
            .iter()
            .map(|mark| match mark {
                Mark::Box { .. } => "box",
                Mark::Number { .. } => "number",
                Mark::Text { .. } => "text",
                Mark::Arrow { .. } => "arrow",
            })
            .collect();
        assert_eq!(kinds, ["box", "number", "number", "text"]);
    });

    let done = cx.debug_bounds("annotate-done").expect("Pronto");
    cx.simulate_click(done.center(), Modifiers::none());
    cx.run_until_parked();
    let (text, chips, open) = composer.read_with(cx, |composer, cx| {
        let input = composer.input.read(cx);
        (
            input.text().to_string(),
            input.chips(),
            composer.annotator.is_some(),
        )
    });
    assert!(!open, "the editor closed");
    let [(at, Chip::Image(copy))] = chips.as_slice() else {
        panic!("one image: {chips:?}");
    };
    assert_eq!(*at, offset, "the copy sits where the image was");
    assert_ne!(*copy, original);
    assert_eq!(image::image_dimensions(copy).unwrap(), (400, 240));
    assert!(
        text.ends_with("\n\nNa imagem:\n1. o campo volta vazio\n2."),
        "{text:?}"
    );
    let untouched = image::open(&original).unwrap().to_rgb8();
    assert!(untouched.pixels().all(|pixel| pixel.0 == [245, 245, 245]));
    std::fs::remove_file(copy).ok();
}

#[gpui::test]
fn undo_takes_back_the_last_mark_and_cancel_changes_nothing(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let original = shot(dir.path());
    let (composer, cx) = open(cx);
    composer.update_in(cx, |composer, window, cx| {
        composer.set_session(session("a"), cx);
        composer.input.update(cx, |input, cx| {
            input.insert_chip(Chip::Image(original.clone()), None, cx)
        });
        composer.open_annotator(original.clone(), original.clone().into(), window, cx);
    });
    cx.run_until_parked();
    let editor = composer
        .read_with(cx, |composer, _| {
            composer.annotator.as_ref().map(|(e, _)| e.clone())
        })
        .expect("the editor opened");
    editor.update_in(cx, |editor, window, cx| {
        editor.pick(Tool::Number, window, cx);
        editor.press_at((50.0, 50.0), window, cx);
        editor.press_at((80.0, 50.0), window, cx);
        editor.undo(cx);
        assert_eq!(editor.marks().len(), 1, "the second number went");
        editor.press_at((90.0, 60.0), window, cx);
        assert!(
            matches!(editor.marks().last(), Some(Mark::Number { n: 2, .. })),
            "numbering goes on from the highest left"
        );
    });
    let cancel = cx.debug_bounds("annotate-cancel").expect("Cancelar");
    cx.simulate_click(cancel.center(), Modifiers::none());
    cx.run_until_parked();
    composer.read_with(cx, |composer, cx| {
        assert!(composer.annotator.is_none());
        let input = composer.input.read(cx);
        assert_eq!(input.chips(), vec![(0, Chip::Image(original.clone()))]);
        assert!(!input.text().contains("Na imagem"));
    });
}

#[gpui::test]
fn a_click_on_the_image_keeps_the_typing_in_the_label_and_the_note(cx: &mut TestAppContext) {
    cx.update(crate::ui::text_input::bind_keys);
    let dir = tempfile::tempdir().unwrap();
    let original = shot(dir.path());
    let (composer, cx) = open(cx);
    composer.update_in(cx, |composer, window, cx| {
        composer.set_session(session("a"), cx);
        composer.input.update(cx, |input, cx| {
            input.insert_chip(Chip::Image(original.clone()), None, cx)
        });
        composer.open_annotator(original.clone(), original.clone().into(), window, cx);
    });
    cx.run_until_parked();
    let editor = composer
        .read_with(cx, |composer, _| {
            composer.annotator.as_ref().map(|(e, _)| e.clone())
        })
        .expect("the editor opened");
    let image = cx.debug_bounds("annotate-image").expect("the image");

    // "Texto": the click opens the label and what is typed goes into it,
    // not to the tool keys ("t" would pick Texto again and drop the label).
    cx.simulate_keystrokes("t");
    cx.simulate_click(image.center(), Modifiers::none());
    cx.run_until_parked();
    cx.simulate_input("botao cortado");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    editor.read_with(cx, |editor, _| {
        assert!(
            matches!(editor.marks(), [Mark::Text { text, .. }] if text == "botao cortado"),
            "{:?}",
            editor.marks()
        );
    });

    // "Número": the click places it and the typing is its note.
    cx.simulate_keystrokes("n");
    cx.simulate_click(
        image.origin + gpui::point(gpui::px(20.0), gpui::px(20.0)),
        Modifiers::none(),
    );
    cx.run_until_parked();
    cx.simulate_input("sem borda");
    let done = cx.debug_bounds("annotate-done").expect("Pronto");
    cx.simulate_click(done.center(), Modifiers::none());
    cx.run_until_parked();
    let (text, chips) = composer.read_with(cx, |composer, cx| {
        let input = composer.input.read(cx);
        (input.text().to_string(), input.chips())
    });
    assert!(text.ends_with("Na imagem:\n1. sem borda"), "{text:?}");
    if let [(_, Chip::Image(copy))] = chips.as_slice() {
        std::fs::remove_file(copy).ok();
    }
}

#[gpui::test]
fn the_pencil_on_a_drawn_copy_brings_back_its_marks_and_swaps_the_list(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let original = shot(dir.path());
    let (composer, cx) = open(cx);
    composer.update_in(cx, |composer, window, cx| {
        composer.set_session(session("a"), cx);
        composer.input.update(cx, |input, cx| {
            input.insert_chip(Chip::Image(original.clone()), None, cx)
        });
        composer.open_annotator(original.clone(), original.clone().into(), window, cx);
    });
    cx.run_until_parked();
    let draw = |cx: &mut gpui::VisualTestContext, at: (f32, f32), note: &str| {
        let editor = composer
            .read_with(cx, |composer, _| {
                composer.annotator.as_ref().map(|(e, _)| e.clone())
            })
            .expect("the editor opened");
        let count = editor.update_in(cx, |editor, window, cx| {
            editor.pick(Tool::Number, window, cx);
            editor.press_at(at, window, cx);
            let n = editor.marks().len();
            editor.write_note(n, note, cx);
            editor.done(cx);
            n
        });
        cx.run_until_parked();
        count
    };
    let copy = |cx: &mut gpui::VisualTestContext| -> String {
        composer.read_with(cx, |composer, cx| {
            match composer.input.read(cx).chips().as_slice() {
                [(_, Chip::Image(path))] => path.clone(),
                chips => panic!("one image: {chips:?}"),
            }
        })
    };

    assert_eq!(draw(cx, (50.0, 50.0), "titulo"), 1);
    let first = copy(cx);
    composer.update_in(cx, |composer, window, cx| {
        composer.open_annotator(first.clone(), first.clone().into(), window, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        draw(cx, (120.0, 80.0), "rodape"),
        2,
        "the first number came back"
    );
    let second = copy(cx);
    let text = composer.read_with(cx, |composer, cx| {
        composer.input.read(cx).text().to_string()
    });
    assert_eq!(text.matches("Na imagem:").count(), 1, "{text:?}");
    assert!(
        text.ends_with("Na imagem:\n1. titulo\n2. rodape"),
        "{text:?}"
    );
    assert_ne!(first, second);
    std::fs::remove_file(first).ok();
    std::fs::remove_file(second).ok();
}
