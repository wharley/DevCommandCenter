//! "Referências" and "Problemas" on the stage, with a language server (a
//! fake one in a thread): ⇧F12's places in their tab, J and ↩ open one with
//! the way back; ⌘⇧M shows the problems and "Consertar todos" asks the agent.

use std::sync::Arc;
use std::time::Duration;

use gpui::{Modifiers, TestAppContext, VisualTestContext};

use super::code_lists::ListKind;
use super::files::FileLoad;
use super::tests::open;
use super::{Stage, StageEvent};
use crate::data::lsp::{Launcher, install_hub};
use crate::screens::file_view::BlameEvent;

const TEXT: &str = "let x = 1;\nconst y = x + 2;\n";

fn wait(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) {
    for _ in 0..400 {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("never happened");
}

fn front(stage: &gpui::Entity<Stage>, cx: &mut VisualTestContext) -> Option<ListKind> {
    stage.read_with(cx, |stage, _| stage.files.as_ref()?.lists.front)
}

#[gpui::test]
fn references_and_problems_open_beside_the_file(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let launcher: Launcher = Arc::new(|_, _, on_event| {
        let (connection, _) = dcc_infra::lsp::fake::connect(on_event);
        Ok(Some((connection, "fake-ls".to_string())))
    });
    let hub = cx.update(|cx| {
        crate::screens::file_view::bind_keys(cx);
        crate::ui::Toaster::init(cx);
        install_hub(launcher, Duration::from_secs(180), cx)
    });
    let (stage, cx, repo, events) = open(cx);
    std::fs::create_dir_all(repo.path().join("src")).unwrap();
    std::fs::write(repo.path().join("src/a.ts"), TEXT).unwrap();
    let root = repo.path().to_string_lossy().into_owned();
    stage.update_in(cx, |stage, window, cx| {
        stage.open_file(root.clone(), "src/a.ts".into(), None, window, cx)
    });
    wait(cx, |cx| {
        hub.read_with(cx, |hub, _| hub.problems(&root).len()) == 2
    });
    let editor = stage.read_with(cx, |stage, _| {
        match &stage.files.as_ref().unwrap().active().unwrap().load {
            Some(FileLoad::Text(view)) => view.clone(),
            _ => panic!("the file as text"),
        }
    });

    // ⇧F12 on the "x" of the second line: the fake names its declaration
    // and the place asked about.
    editor.update(cx, |view, cx| {
        view.focus(Some(2), cx);
        view.caret_to_column(10, dcc_infra::lsp::Encoding::Utf8, cx);
    });
    cx.simulate_keystrokes("shift-f12");
    wait(cx, |cx| front(&stage, cx) == Some(ListKind::References));
    cx.run_until_parked();
    assert!(cx.debug_bounds("stage-references-tab").is_some());
    assert!(cx.debug_bounds("reference-0").is_some());
    assert!(cx.debug_bounds("reference-1").is_some());
    // The file's tab stays, behind the list.
    assert!(cx.debug_bounds("stage-file-tab-0").is_some());

    // K up to the declaration, ↩ opens it; ⌃- will come back.
    cx.simulate_keystrokes("k enter");
    cx.run_until_parked();
    assert_eq!(front(&stage, cx), None);
    let back = stage.read_with(cx, |stage, _| stage.way_back().cloned());
    assert_eq!(back.map(|place| place.line), Some(1));

    // ⌘⇧M: the problems, live from the server.
    cx.simulate_keystrokes("cmd-shift-m");
    cx.run_until_parked();
    assert_eq!(front(&stage, cx), Some(ListKind::Problems));
    assert!(cx.debug_bounds("problem-0").is_some());
    assert!(cx.debug_bounds("problem-1").is_some());
    let fix_all = cx
        .debug_bounds("problems-fix-all")
        .expect("Consertar todos");
    cx.simulate_click(fix_all.center(), Modifiers::none());
    cx.run_until_parked();
    let asked = events.borrow().iter().find_map(|event| match event {
        StageEvent::Blame(BlameEvent::AskAgent(prompt)) => Some(prompt.clone()),
        _ => None,
    });
    let asked = asked.expect("the agent asked");
    assert!(asked.starts_with("Conserte estes 2 problemas:"), "{asked}");
    assert!(asked.contains("`src/a.ts` linha 2 (X1)"), "{asked}");

    // ⌘⇧M again puts the file back in front; both tabs stay.
    cx.simulate_keystrokes("cmd-shift-m");
    cx.run_until_parked();
    assert_eq!(front(&stage, cx), None);
    assert!(cx.debug_bounds("stage-problems-tab").is_some());
    assert!(cx.debug_bounds("stage-references-tab").is_some());
}
