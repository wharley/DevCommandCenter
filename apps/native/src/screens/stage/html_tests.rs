//! An HTML file on the stage, with a fake page for the engine: it opens on
//! its page, switches to its code and back, reloads when the file changes,
//! hides behind the Chat, and a changed one offers "Visualizar".

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{Modifiers, TestAppContext, VisualTestContext};

use super::html_view::PreviewPages;
use super::tests::{open, request};
use crate::screens::browser::page::{FakePage, Page};
use crate::screens::browser::preview_page::{PreviewSource, preview_url};

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector}"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

fn last_visibility(page: &FakePage) -> Option<String> {
    page.calls
        .borrow()
        .iter()
        .rev()
        .find(|call| call.starts_with("visible"))
        .cloned()
}

#[gpui::test]
fn an_html_file_opens_on_its_page_and_switches_to_its_code(cx: &mut TestAppContext) {
    let (stage, cx, repo, _) = open(cx);
    let pages: Rc<RefCell<Vec<Rc<FakePage>>>> = Rc::default();
    let made = pages.clone();
    cx.update(|_, cx| {
        cx.set_global(PreviewPages(Rc::new(move |_, source, _, _| {
            let page = Rc::new(FakePage::default());
            if let PreviewSource::Folder { relative, .. } = source {
                page.load_url(&preview_url(relative));
            }
            made.borrow_mut().push(page.clone());
            Ok(page as Rc<dyn Page>)
        })))
    });
    std::fs::create_dir_all(repo.path().join("docs")).unwrap();
    let file = repo.path().join("docs/relatório.html");
    std::fs::write(&file, "<h1>oi</h1>").unwrap();
    let root = repo.path().to_string_lossy().into_owned();
    stage.update_in(cx, |stage, window, cx| {
        stage.open_file(root, "docs/relatório.html".into(), None, window, cx)
    });
    cx.run_until_parked();
    // Its page, on the project's own address.
    let page = pages.borrow().first().cloned().expect("the page");
    assert!(
        page.url
            .borrow()
            .as_deref()
            .is_some_and(|url| url.ends_with("/docs/relat%C3%B3rio.html"))
    );
    assert_eq!(last_visibility(&page).as_deref(), Some("visible true"));
    assert!(cx.debug_bounds("html-view").is_some());
    // "Código": the editor, the page out of the way; and back.
    click(cx, "stage-html-code");
    assert_eq!(last_visibility(&page).as_deref(), Some("visible false"));
    stage.read_with(cx, |stage, _| {
        let file = stage.files.as_ref().unwrap().active().unwrap();
        assert!(!file.html.as_ref().unwrap().showing);
        assert!(matches!(file.load, Some(super::files::FileLoad::Text(_))));
    });
    click(cx, "stage-html-preview");
    assert_eq!(last_visibility(&page).as_deref(), Some("visible true"));
    // The agent rewrites it: the page reloads by itself.
    std::fs::write(&file, "<h1>tchau</h1>").unwrap();
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(page.calls.borrow().iter().any(|call| call == "reload"));
    // Behind the Chat it hides.
    stage.update(cx, |stage, cx| stage.show_chat(cx));
    cx.run_until_parked();
    assert_eq!(last_visibility(&page).as_deref(), Some("visible false"));
    // A changed HTML file's diff offers its page.
    let mut changed = request(repo.path());
    changed.path = "docs/relatório.html".into();
    changed.name = "relatório.html".into();
    changed.status = "?".into();
    stage.update_in(cx, |stage, window, cx| stage.open_diff(changed, window, cx));
    cx.run_until_parked();
    click(cx, "stage-diff-preview");
    stage.read_with(cx, |stage, _| {
        assert!(stage.diff.is_none());
        let file = stage.files.as_ref().unwrap().active().unwrap();
        assert_eq!(file.path, "docs/relatório.html");
        assert!(file.html.as_ref().is_some_and(|html| html.showing));
    });
}
