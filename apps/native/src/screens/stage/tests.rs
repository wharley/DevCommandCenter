//! The stage driven headlessly: a change's diff on it, the Chat tab and
//! back, Esc, the agent's work marked on the Chat tab, and closing.

use dcc_core::domain::workspace_git::WorkspaceGitPreviewScope;
use gpui::{Modifiers, TestAppContext, WindowAppearance, px, size};

use super::{DiffLoad, DiffRequest, ShowChat, Stage, StageEvent};
use crate::test_support::git_checkout;
use crate::theme::{Theme, ThemePreference};

pub(super) fn request(root: &std::path::Path) -> DiffRequest {
    DiffRequest {
        root: root.to_string_lossy().into_owned(),
        path: "src/main.rs".into(),
        name: "main.rs".into(),
        status: "M".into(),
        scope: WorkspaceGitPreviewScope::Unstaged,
        base: None,
        from_changes: true,
        review: None,
    }
}

pub(super) fn open(
    cx: &mut TestAppContext,
) -> (
    gpui::Entity<Stage>,
    &mut gpui::VisualTestContext,
    tempfile::TempDir,
    std::rc::Rc<std::cell::RefCell<Vec<StageEvent>>>,
) {
    cx.update(|cx| {
        cx.set_global(Theme::new(ThemePreference::Light, WindowAppearance::Light));
        crate::i18n::I18n::init(crate::i18n::Locale::PtBr, cx);
        super::bind_keys(cx);
    });
    let repo = git_checkout(&[("src/main.rs", "fn main() {}\n")]);
    std::fs::write(repo.path().join("src/main.rs"), "fn main() { run(); }\n").unwrap();
    let (stage, cx) = cx.add_window_view(|_, cx| Stage::new(cx));
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = events.clone();
    stage.update(cx, |_, cx| {
        cx.subscribe_self(move |_, event: &StageEvent, _| seen.borrow_mut().push(event.clone()))
            .detach();
    });
    cx.simulate_resize(size(px(900.0), px(700.0)));
    (stage, cx, repo, events)
}

#[gpui::test]
fn a_change_opens_over_the_chat_and_the_chat_tab_shrinks_it(cx: &mut TestAppContext) {
    let (stage, cx, repo, events) = open(cx);
    let request = request(repo.path());
    stage.update_in(cx, |stage, window, cx| stage.open_diff(request, window, cx));
    cx.run_until_parked();
    stage.read_with(cx, |stage, _| {
        assert!(stage.has_content());
        assert!(!stage.chat_active());
        let diff = stage.diff.as_ref().unwrap();
        assert!(matches!(diff.load, DiffLoad::Ready(_)), "the change's diff");
    });
    assert!(cx.debug_bounds("diff-view").is_some());
    // The Chat tab: only the strip stays.
    let chat = cx.debug_bounds("stage-chat").unwrap();
    cx.simulate_click(chat.center(), Modifiers::none());
    stage.read_with(cx, |stage, _| assert!(stage.chat_active()));
    // Back to the diff, then Esc goes to the Chat again.
    let tab = cx.debug_bounds("stage-diff-tab").unwrap();
    cx.simulate_click(tab.center(), Modifiers::none());
    stage.read_with(cx, |stage, _| assert!(!stage.chat_active()));
    cx.dispatch_action(ShowChat);
    stage.read_with(cx, |stage, _| assert!(stage.chat_active()));
    // Closing tells where to go back.
    stage.update(cx, |stage, cx| stage.close(cx));
    stage.read_with(cx, |stage, _| assert!(!stage.has_content()));
    assert_eq!(
        events.borrow().as_slice(),
        &[StageEvent::Closed { to_changes: true }]
    );
}

#[gpui::test]
fn a_turn_that_ends_behind_the_content_marks_the_chat_tab(cx: &mut TestAppContext) {
    let (stage, cx, repo, _) = open(cx);
    let request = request(repo.path());
    stage.update_in(cx, |stage, window, cx| stage.open_diff(request, window, cx));
    cx.run_until_parked();
    stage.update(cx, |stage, cx| stage.set_agent_working(true, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("stage-chat-working").is_some());
    stage.update(cx, |stage, cx| stage.set_agent_working(false, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("stage-chat-unread").is_some());
    // Seen once the Chat comes forward.
    stage.update(cx, |stage, cx| stage.show_chat(cx));
    stage.read_with(cx, |stage, _| assert!(!stage.chat_unread));
}

#[gpui::test]
fn a_missing_file_says_so(cx: &mut TestAppContext) {
    let (stage, cx, repo, _) = open(cx);
    let mut request = request(repo.path());
    request.root = repo.path().join("nowhere").to_string_lossy().into_owned();
    stage.update_in(cx, |stage, window, cx| stage.open_diff(request, window, cx));
    cx.run_until_parked();
    stage.read_with(cx, |stage, _| {
        assert!(matches!(
            stage.diff.as_ref().unwrap().load,
            DiffLoad::Failed(_)
        ));
    });
}

#[gpui::test]
fn a_modified_file_reads_side_by_side_and_a_new_one_in_one_column(cx: &mut TestAppContext) {
    let (stage, cx, repo, _) = open(cx);
    let modified = request(repo.path());
    stage.update_in(cx, |stage, window, cx| {
        stage.open_diff(modified, window, cx)
    });
    cx.run_until_parked();
    let split = |stage: &gpui::Entity<Stage>, cx: &mut gpui::VisualTestContext| {
        stage.read_with(cx, |stage, cx| match &stage.diff.as_ref().unwrap().load {
            DiffLoad::Ready(view) => view.read(cx).split,
            _ => panic!("ready"),
        })
    };
    assert!(split(&stage, cx), "modified: side by side");
    std::fs::write(repo.path().join("new.rs"), "fn new() {}\n").unwrap();
    let mut added = request(repo.path());
    added.path = "new.rs".into();
    added.name = "new.rs".into();
    added.status = "?".into();
    stage.update_in(cx, |stage, window, cx| stage.open_diff(added, window, cx));
    cx.run_until_parked();
    assert!(!split(&stage, cx), "new: one column");
}

#[gpui::test]
fn a_new_image_shows_as_a_picture_and_a_binary_as_a_card(cx: &mut TestAppContext) {
    let (stage, cx, repo, _) = open(cx);
    let picture = image::RgbaImage::from_pixel(5, 2, image::Rgba([10, 20, 30, 255]));
    picture.save(repo.path().join("shot.png")).unwrap();
    std::fs::write(
        repo.path().join("font.woff2"),
        b"wOF2\0\x01\x02\x03\x04\x05\x06\x07",
    )
    .unwrap();
    let mut added = request(repo.path());
    added.path = "shot.png".into();
    added.name = "shot.png".into();
    added.status = "?".into();
    stage.update_in(cx, |stage, window, cx| stage.open_diff(added, window, cx));
    cx.run_until_parked();
    stage.read_with(cx, |stage, cx| {
        let DiffLoad::Image {
            before: None,
            after: Some(view),
        } = &stage.diff.as_ref().unwrap().load
        else {
            panic!("a picture, not text");
        };
        assert!(matches!(
            view.read(cx).picture,
            super::image::Picture::Ready {
                width: 5,
                height: 2,
                ..
            }
        ));
    });
    assert!(cx.debug_bounds("stage-image-diff").is_some());
    // "Copiar" puts the picture itself on the clipboard.
    let copy = cx.debug_bounds("image-copy").expect("the copy button");
    cx.simulate_click(copy.center(), Modifiers::none());
    let copied = cx.update(|_, cx| cx.read_from_clipboard());
    assert!(matches!(
        copied.as_ref().and_then(|item| item.entries().first()),
        Some(gpui::ClipboardEntry::Image(image)) if image.format() == gpui::ImageFormat::Png
    ));
    let mut binary = request(repo.path());
    binary.path = "font.woff2".into();
    binary.name = "font.woff2".into();
    binary.status = "?".into();
    stage.update_in(cx, |stage, window, cx| stage.open_diff(binary, window, cx));
    cx.run_until_parked();
    stage.read_with(cx, |stage, _| {
        assert!(matches!(
            stage.diff.as_ref().unwrap().load,
            DiffLoad::Binary {
                before: None,
                after: Some(12)
            }
        ));
    });
    assert!(cx.debug_bounds("stage-diff-binary-card").is_some());
    // The same file in "Arquivos" is a card too, not its bytes as text.
    let root = repo.path().to_string_lossy().into_owned();
    stage.update_in(cx, |stage, window, cx| {
        stage.open_file(root, "font.woff2".into(), None, window, cx)
    });
    cx.run_until_parked();
    stage.read_with(cx, |stage, _| {
        let file = stage.files.as_ref().unwrap().active().unwrap();
        assert!(matches!(
            file.load,
            Some(super::files::FileLoad::Binary(12))
        ));
    });
    assert!(cx.debug_bounds("stage-file-binary-card").is_some());
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn a_pdf_shows_its_pages_in_the_diff_and_as_a_file(cx: &mut TestAppContext) {
    use crate::screens::file_preview::pdf_pages::tests::two_pages;
    let (stage, cx, repo, _) = open(cx);
    std::fs::write(repo.path().join("plano.pdf"), two_pages()).unwrap();
    let mut added = request(repo.path());
    added.path = "plano.pdf".into();
    added.name = "plano.pdf".into();
    added.status = "?".into();
    stage.update_in(cx, |stage, window, cx| stage.open_diff(added, window, cx));
    cx.run_until_parked();
    stage.read_with(cx, |stage, cx| {
        let DiffLoad::Pdf {
            before: None,
            after: Some(view),
        } = &stage.diff.as_ref().unwrap().load
        else {
            panic!("its pages, not its source");
        };
        let super::pdf_view::Document::Ready(pages) = &view.read(cx).document else {
            panic!("the pages drawn");
        };
        assert_eq!((pages.pages.len(), pages.total), (2, 2));
    });
    assert!(cx.debug_bounds("pdf-view-page-2").is_some());
    assert!(cx.debug_bounds("pdf-view-bar").is_some());
    // The same file in "Arquivos" draws its pages too.
    let root = repo.path().to_string_lossy().into_owned();
    stage.update_in(cx, |stage, window, cx| {
        stage.open_file(root, "plano.pdf".into(), None, window, cx)
    });
    cx.run_until_parked();
    stage.read_with(cx, |stage, _| {
        let file = stage.files.as_ref().unwrap().active().unwrap();
        assert!(matches!(file.load, Some(super::files::FileLoad::Pdf(_))));
    });
    assert!(cx.debug_bounds("pdf-view-page-1").is_some());
    let zoom_in = cx.debug_bounds("pdf-zoom-in").expect("the zoom");
    cx.simulate_click(zoom_in.center(), Modifiers::none());
    stage.read_with(cx, |stage, cx| {
        let Some(super::files::FileLoad::Pdf(view)) =
            &stage.files.as_ref().unwrap().active().unwrap().load
        else {
            unreachable!()
        };
        assert!(matches!(view.read(cx).zoom, super::image::Zoom::Manual(_)));
    });
}

fn open_files(
    cx: &mut TestAppContext,
) -> (
    gpui::Entity<Stage>,
    &mut gpui::VisualTestContext,
    tempfile::TempDir,
    std::rc::Rc<std::cell::RefCell<Vec<StageEvent>>>,
) {
    let (stage, cx, repo, events) = open(cx);
    std::fs::write(repo.path().join("a.rs"), "fn a() {}\n").unwrap();
    std::fs::write(repo.path().join("b.rs"), "fn b() {}\n").unwrap();
    std::fs::write(repo.path().join("c.rs"), "fn c() {}\n").unwrap();
    (stage, cx, repo, events)
}

fn tab_names(stage: &gpui::Entity<Stage>, cx: &mut gpui::VisualTestContext) -> Vec<(String, bool)> {
    stage.read_with(cx, |stage, _| {
        stage
            .files
            .as_ref()
            .map(|tabs| {
                tabs.files
                    .iter()
                    .map(|file| (file.path.clone(), file.preview))
                    .collect()
            })
            .unwrap_or_default()
    })
}

#[gpui::test]
fn files_open_as_previews_that_pin_and_close_to_a_neighbour(cx: &mut TestAppContext) {
    let (stage, cx, repo, events) = open_files(cx);
    let root = repo.path().to_string_lossy().into_owned();
    let open = |stage: &gpui::Entity<Stage>, cx: &mut gpui::VisualTestContext, path: &str| {
        let (root, path) = (root.clone(), path.to_string());
        stage.update_in(cx, |stage, window, cx| {
            stage.open_file(root, path, None, window, cx)
        });
        cx.run_until_parked();
    };
    open(&stage, cx, "a.rs");
    stage.read_with(cx, |stage, _| {
        let file = stage.files.as_ref().unwrap().active().unwrap();
        assert!(matches!(file.load, Some(super::files::FileLoad::Text(_))));
    });
    assert!(cx.debug_bounds("file-view").is_some());
    // The next preview takes the preview's place.
    open(&stage, cx, "b.rs");
    assert_eq!(tab_names(&stage, cx), vec![("b.rs".into(), true)]);
    // A double-click pins it; the next file opens beside it.
    let tab = cx.debug_bounds("stage-file-tab-0").unwrap();
    cx.simulate_click(tab.center(), gpui::Modifiers::none());
    cx.simulate_click(tab.center(), gpui::Modifiers::none());
    stage.update(cx, |stage, cx| stage.pin_file(0, cx));
    open(&stage, cx, "c.rs");
    assert_eq!(
        tab_names(&stage, cx),
        vec![("b.rs".into(), false), ("c.rs".into(), true)]
    );
    // Only the active tab keeps its file read.
    stage.read_with(cx, |stage, _| {
        let tabs = stage.files.as_ref().unwrap();
        assert_eq!(tabs.active, 1);
        assert!(tabs.files[0].load.is_none());
    });
    // Closing the active tab brings its neighbour; the last closes the files.
    stage.update_in(cx, |stage, window, cx| stage.close_file(1, window, cx));
    cx.run_until_parked();
    stage.read_with(cx, |stage, _| {
        let tabs = stage.files.as_ref().unwrap();
        assert_eq!(tabs.active().unwrap().path, "b.rs");
        assert!(tabs.active().unwrap().load.is_some(), "read again");
    });
    stage.update_in(cx, |stage, window, cx| stage.close_file(0, window, cx));
    stage.read_with(cx, |stage, _| assert!(!stage.has_content()));
    assert_eq!(
        events.borrow().as_slice(),
        &[StageEvent::Closed { to_changes: false }]
    );
}

#[gpui::test]
fn an_image_shows_as_a_picture_and_a_missing_file_says_so(cx: &mut TestAppContext) {
    let (stage, cx, repo, _) = open_files(cx);
    let picture = image::RgbaImage::from_pixel(4, 3, image::Rgba([10, 20, 30, 255]));
    picture.save(repo.path().join("shot.png")).unwrap();
    let root = repo.path().to_string_lossy().into_owned();
    let read_root = root.clone();
    stage.update_in(cx, |stage, window, cx| {
        stage.open_file(read_root, "shot.png".into(), None, window, cx)
    });
    cx.run_until_parked();
    stage.read_with(cx, |stage, cx| {
        let file = stage.files.as_ref().unwrap().active().unwrap();
        let Some(super::files::FileLoad::Image(view)) = &file.load else {
            panic!("an image tab");
        };
        assert!(matches!(
            view.read(cx).picture,
            super::image::Picture::Ready {
                width: 4,
                height: 3,
                ..
            }
        ));
    });
    assert!(cx.debug_bounds("image-view-bar").is_some());
    stage.update_in(cx, |stage, window, cx| {
        stage.open_file(root, "gone.rs".into(), None, window, cx)
    });
    cx.run_until_parked();
    stage.read_with(cx, |stage, _| {
        let file = stage.files.as_ref().unwrap().active().unwrap();
        assert!(matches!(file.load, Some(super::files::FileLoad::Failed(_))));
    });
}

#[gpui::test]
fn a_diff_replaces_the_files_and_a_file_replaces_the_diff(cx: &mut TestAppContext) {
    let (stage, cx, repo, _) = open_files(cx);
    let root = repo.path().to_string_lossy().into_owned();
    stage.update_in(cx, |stage, window, cx| {
        stage.open_file(root.clone(), "a.rs".into(), Some(1), window, cx)
    });
    cx.run_until_parked();
    let diff = request(repo.path());
    stage.update_in(cx, |stage, window, cx| stage.open_diff(diff, window, cx));
    stage.read_with(cx, |stage, _| {
        assert!(stage.files.is_none() && stage.diff.is_some())
    });
    stage.update_in(cx, |stage, window, cx| {
        stage.open_file(root, "a.rs".into(), None, window, cx)
    });
    stage.read_with(cx, |stage, _| {
        assert!(stage.diff.is_none() && stage.files.is_some())
    });
}

fn edit(stage: &gpui::Entity<Stage>, cx: &mut gpui::VisualTestContext, text: &str) {
    let view = stage.read_with(cx, |stage, _| {
        match &stage.files.as_ref().unwrap().active().unwrap().load {
            Some(super::files::FileLoad::Text(view)) => view.clone(),
            _ => panic!("an editor"),
        }
    });
    view.update(cx, |view, cx| view.insert(text, cx));
    cx.run_until_parked();
}

fn requests(server: std::thread::JoinHandle<Vec<(String, String)>>) -> Vec<serde_json::Value> {
    server
        .join()
        .unwrap()
        .into_iter()
        .map(|(_, body)| serde_json::from_str(&body).unwrap())
        .collect()
}

#[gpui::test]
fn an_edit_pins_the_tab_and_saving_writes_through_the_desktop(cx: &mut TestAppContext) {
    let (stage, cx, repo, _) = open_files(cx);
    cx.update(|_, cx| {
        crate::ui::Toaster::init(cx);
        crate::screens::file_view::bind_keys(cx);
    });
    let (port, server) = crate::test_support::fake_desktop_routes(vec![(
        "/api/v1/files/write",
        200,
        r#"{"bytesWritten":12,"conflicted":false,"diskContent":null}"#.to_string(),
    )]);
    stage.update(cx, |stage, _| {
        stage.endpoint = Some(crate::data::desktop_api::DesktopApi::new(port, "k"))
    });
    let root = repo.path().to_string_lossy().into_owned();
    stage.update_in(cx, |stage, window, cx| {
        stage.open_file(root, "a.rs".into(), None, window, cx)
    });
    cx.run_until_parked();
    edit(&stage, cx, "// ");
    assert!(cx.debug_bounds("stage-file-unsaved-0").is_some());
    assert_eq!(
        tab_names(&stage, cx),
        vec![("a.rs".into(), false)],
        "pinned"
    );
    cx.dispatch_action(super::Save);
    cx.run_until_parked();
    stage.read_with(cx, |stage, cx| {
        let file = stage.files.as_ref().unwrap().active().unwrap();
        assert!(!file.is_dirty(cx), "saved");
    });
    let toasts = cx.update(|_, cx| crate::ui::Toaster::messages(cx));
    assert!(
        toasts.iter().any(|toast| toast == "a.rs salvo"),
        "{toasts:?}"
    );
    let body = &requests(server)[0];
    assert_eq!(body["relativePath"], "a.rs");
    assert_eq!(body["content"], "// fn a() {}\n");
    assert_eq!(body["expectedPrevious"], "fn a() {}\n");
}

#[gpui::test]
fn a_disk_that_moved_on_asks_how_to_reconcile(cx: &mut TestAppContext) {
    let (stage, cx, repo, _) = open_files(cx);
    cx.update(|_, cx| crate::ui::Toaster::init(cx));
    let (port, server) = crate::test_support::fake_desktop_routes(vec![
        (
            "/api/v1/files/write",
            200,
            r#"{"bytesWritten":0,"conflicted":true,"diskContent":"fn agent() {}\n"}"#.to_string(),
        ),
        (
            "/api/v1/files/write",
            200,
            r#"{"bytesWritten":12,"conflicted":false,"diskContent":null}"#.to_string(),
        ),
    ]);
    stage.update(cx, |stage, _| {
        stage.endpoint = Some(crate::data::desktop_api::DesktopApi::new(port, "k"))
    });
    let root = repo.path().to_string_lossy().into_owned();
    stage.update_in(cx, |stage, window, cx| {
        stage.open_file(root, "a.rs".into(), None, window, cx)
    });
    cx.run_until_parked();
    edit(&stage, cx, "// ");
    stage.update(cx, |stage, cx| stage.save(cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("reconcile-dialog").is_some());
    stage.read_with(cx, |stage, _| {
        let reconcile = stage.reconcile.as_ref().unwrap();
        assert_eq!(reconcile.disk, "fn agent() {}\n");
    });
    // "Sobrescrever com a minha" writes past the guard.
    stage.update(cx, |stage, cx| stage.overwrite(cx));
    cx.run_until_parked();
    stage.read_with(cx, |stage, cx| {
        assert!(stage.reconcile.is_none());
        assert!(!stage.files.as_ref().unwrap().active().unwrap().is_dirty(cx));
    });
    let bodies = requests(server);
    assert_eq!(bodies[1]["expectedPrevious"], serde_json::Value::Null);
}

#[gpui::test]
fn taking_the_disk_replaces_the_edit_and_an_unsaved_tab_asks_before_closing(
    cx: &mut TestAppContext,
) {
    let (stage, cx, repo, events) = open_files(cx);
    cx.update(|_, cx| crate::ui::Toaster::init(cx));
    let (port, _server) = crate::test_support::fake_desktop_routes(vec![(
        "/api/v1/files/write",
        200,
        r#"{"bytesWritten":0,"conflicted":true,"diskContent":"disk\n"}"#.to_string(),
    )]);
    stage.update(cx, |stage, _| {
        stage.endpoint = Some(crate::data::desktop_api::DesktopApi::new(port, "k"))
    });
    let root = repo.path().to_string_lossy().into_owned();
    stage.update_in(cx, |stage, window, cx| {
        stage.open_file(root, "a.rs".into(), None, window, cx)
    });
    cx.run_until_parked();
    edit(&stage, cx, "x");
    stage.update(cx, |stage, cx| stage.save(cx));
    cx.run_until_parked();
    stage.update(cx, |stage, cx| stage.take_disk(cx));
    stage.read_with(cx, |stage, cx| {
        let file = stage.files.as_ref().unwrap().active().unwrap();
        let Some(super::files::FileLoad::Text(view)) = &file.load else {
            panic!("an editor")
        };
        assert_eq!(view.read(cx).text(), "disk\n");
        assert!(!file.is_dirty(cx));
    });
    // An unsaved tab asks before it goes; the answer closes it.
    edit(&stage, cx, "y");
    stage.update_in(cx, |stage, window, cx| {
        stage.request_close_file(0, window, cx)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("discard-confirm").is_some());
    stage.read_with(cx, |stage, _| assert!(stage.has_content()));
    let confirm = cx.debug_bounds("discard-confirm").unwrap();
    cx.simulate_click(confirm.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    stage.read_with(cx, |stage, _| assert!(!stage.has_content()));
    assert_eq!(
        events.borrow().last(),
        Some(&StageEvent::Closed { to_changes: false })
    );
}
