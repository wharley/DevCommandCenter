//! A menu's keys stay its own: inside a dialog, Esc closes the menu and then,
//! with the keyboard back where it was, the dialog.

use gpui::{Context, Modifiers, Render, TestAppContext, Window, WindowAppearance, div, prelude::*};

use super::{Menu, MenuItem};
use crate::theme::{Theme, ThemePreference};
use crate::ui::Dialog;

#[derive(Default)]
struct Sheet {
    closed: usize,
    picked: usize,
}

impl Render for Sheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (close, pick) = (cx.entity(), cx.entity());
        Dialog::new("sheet", move |_, cx| {
            close.update(cx, |sheet, _| sheet.closed += 1)
        })
        .child(Menu::dropdown(
            "menu",
            |_| {
                div()
                    .debug_selector(|| "trigger".into())
                    .child("Skills")
                    .into_any_element()
            },
            move |_, _| {
                let pick = pick.clone();
                vec![
                    MenuItem::new("design", move |_, cx| {
                        pick.update(cx, |sheet, _| sheet.picked += 1)
                    })
                    .into(),
                ]
            },
        ))
    }
}

#[gpui::test]
fn escape_closes_the_menu_and_then_the_dialog(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
    });
    let (sheet, cx) = cx.add_window_view(|_, _| Sheet::default());
    let seen = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        let open = cx.debug_bounds("menu-panel").is_some();
        sheet.read_with(cx, |sheet, _| (open, sheet.picked, sheet.closed))
    };
    let open = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        let trigger = cx.debug_bounds("trigger").unwrap();
        cx.simulate_click(trigger.center(), Modifiers::none());
    };
    open(cx);
    assert_eq!(seen(cx), (true, 0, 0));
    cx.simulate_keystrokes("escape");
    assert_eq!(seen(cx), (false, 0, 0), "the dialog stays");
    // Picking with the keyboard leaves the dialog open and listening.
    open(cx);
    cx.simulate_keystrokes("down enter");
    assert_eq!(seen(cx), (false, 1, 0));
    cx.simulate_keystrokes("escape");
    assert_eq!(seen(cx), (false, 1, 1), "then the dialog closes");
}
