use gpui::{Entity, TestAppContext, VisualTestContext};

use super::Shell;
use super::browser_kept::{IDLE, MAX_ALIVE};
use super::tests::open_shell;
use crate::prefs::Prefs;
use crate::screens::browser::BrowserSurface;
use crate::screens::browser::page::{FakePage, Page};

/// The task on screen, and its Browser opened.
pub(super) fn open_task_browser(shell: &Entity<Shell>, task: &str, cx: &mut VisualTestContext) {
    show_task(shell, task, cx);
    shell.update_in(cx, |shell, window, cx| {
        if !shell.browser_open() {
            shell.open_browser(Some(format!("https://example.com/{task}")), window, cx);
        }
    });
    cx.run_until_parked();
}

/// The task's conversation on screen (the shell follows it).
pub(super) fn show_task(shell: &Entity<Shell>, task: &str, cx: &mut VisualTestContext) {
    let conversation = shell.read_with(cx, |shell, _| shell.conversation.clone());
    conversation.update(cx, |view, cx| {
        view.show_loaded(
            crate::data::conversation::Conversation {
                task_id: task.into(),
                session_id: Some(format!("s-{task}")),
                root_path: Some("/tmp/dcc-browser-kept".into()),
                last_sequence: 1,
                ..Default::default()
            },
            cx,
        )
    });
    cx.run_until_parked();
}

fn shown_surface(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Entity<BrowserSurface>> {
    shell.read_with(cx, |shell, _| {
        shell.browser.open.as_ref().map(|open| open.surface.clone())
    })
}

fn kept(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |shell, _| shell.kept_browser_tasks())
}

pub(super) fn fake_pages(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, _| {
        shell.browser.pages = std::rc::Rc::new(|_, _, _, _| {
            Ok(std::rc::Rc::new(FakePage::default()) as std::rc::Rc<dyn Page>)
        });
    });
}

#[gpui::test]
fn another_task_hides_the_browser_and_coming_back_shows_the_same_page(
    cx: &mut TestAppContext,
) {
    let (shell, cx, _dir) = open_shell(cx, Prefs::default());
    fake_pages(&shell, cx);
    open_task_browser(&shell, "t1", cx);
    let first = shown_surface(&shell, cx).expect("t1's Browser");

    show_task(&shell, "t2", cx);
    assert!(shown_surface(&shell, cx).is_none(), "t2 has no Browser of its own");
    assert_eq!(kept(&shell, cx), ["t1"]);
    assert!(!first.read_with(cx, |surface, _| surface.shown), "hidden, not closed");

    show_task(&shell, "t1", cx);
    let back = shown_surface(&shell, cx).expect("t1's Browser back");
    assert_eq!(back, first, "the very same page");
    assert!(kept(&shell, cx).is_empty());
}

#[gpui::test]
fn past_the_limit_the_oldest_hidden_browser_closes(cx: &mut TestAppContext) {
    let (shell, cx, _dir) = open_shell(cx, Prefs::default());
    fake_pages(&shell, cx);
    let tasks: Vec<String> = (1..=MAX_ALIVE + 1).map(|n| format!("t{n}")).collect();
    for task in &tasks {
        open_task_browser(&shell, task, cx);
    }
    // t5 on screen, three kept: t1, the oldest, closed.
    assert_eq!(kept(&shell, cx), ["t2", "t3", "t4"]);
    assert!(shown_surface(&shell, cx).is_some());
}

#[gpui::test]
fn a_browser_hidden_for_half_an_hour_closes(cx: &mut TestAppContext) {
    let (shell, cx, _dir) = open_shell(cx, Prefs::default());
    fake_pages(&shell, cx);
    open_task_browser(&shell, "t1", cx);
    open_task_browser(&shell, "t2", cx);
    assert_eq!(kept(&shell, cx), ["t1"]);

    // The clock is not advanced: half an hour of every timer would run.
    let start = cx.executor().now();
    shell.update(cx, |shell, cx| shell.close_browsers_idle_at(start + IDLE / 2, cx));
    assert_eq!(kept(&shell, cx), ["t1"], "still within the half hour");

    shell.update(cx, |shell, cx| shell.close_browsers_idle_at(start + IDLE, cx));
    assert!(kept(&shell, cx).is_empty());
    assert!(shown_surface(&shell, cx).is_some(), "the one on screen stays");
}

#[gpui::test]
fn an_allowed_test_opens_behind_what_the_person_is_seeing(cx: &mut TestAppContext) {
    let (shell, cx, _dir) = open_shell(cx, Prefs::default());
    fake_pages(&shell, cx);
    open_task_browser(&shell, "t1", cx);
    let on_screen = shown_surface(&shell, cx).expect("t1's Browser");
    let test = |id: &str| crate::data::browser_opens::OpenRequest {
        request_id: id.into(),
        workspace_id: "t2".into(),
        session_id: "s-t2".into(),
        url: "http://localhost:4100/".into(),
        preapproved: true,
        test_profile: "p-1".into(),
        ..Default::default()
    };
    for id in ["r-1", "r-2"] {
        shell.update_in(cx, |shell, window, cx| shell.open_behind(test(id), window, cx));
        cx.run_until_parked();
    }
    assert_eq!(shown_surface(&shell, cx), Some(on_screen), "nobody was moved");
    assert_eq!(kept(&shell, cx), ["t2"], "one page for the task");

    show_task(&shell, "t2", cx);
    let surface = shown_surface(&shell, cx).expect("the test's page");
    surface.read_with(cx, |surface, _| {
        assert!(surface.has_page(), "made without being drawn");
        assert_eq!(surface.request.test_profile.as_deref(), Some("p-1"));
    });
}

#[gpui::test]
fn a_machines_page_opens_here_behind_and_the_person_hears_of_it(cx: &mut TestAppContext) {
    use crate::screens::browser::approval::ApprovalEvent;
    let (shell, cx, _dir) = open_shell(cx, Prefs::default());
    fake_pages(&shell, cx);
    open_task_browser(&shell, "t1", cx);
    let on_screen = shown_surface(&shell, cx).expect("t1's Browser");
    let lent = |task: &str, preapproved| crate::data::browser_opens::OpenRequest {
        request_id: "bl-r-1".into(),
        workspace_id: task.into(),
        session_id: format!("s-{task}"),
        url: "https://vercel.com/deploys".into(),
        machine: "Servidor".into(),
        machine_id: "m-1".into(),
        here: true,
        preapproved,
        ..Default::default()
    };
    let approvals = shell.read_with(cx, |shell, _| shell.browser_approvals.clone());
    crate::ui::attention::take_sent();
    approvals.update(cx, |_, cx| cx.emit(ApprovalEvent::Open(lent("t2", true))));
    cx.run_until_parked();
    assert_eq!(
        shown_surface(&shell, cx),
        Some(on_screen),
        "nobody was moved"
    );
    assert_eq!(kept(&shell, cx), ["t2"]);
    let sent = crate::ui::attention::take_sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, "Servidor abriu uma página");

    show_task(&shell, "t2", cx);
    let surface = shown_surface(&shell, cx).expect("its page");
    surface.read_with(cx, |surface, _| {
        assert!(surface.has_page());
        assert!(!surface.watches_machine(), "this Mac's own page");
        assert_eq!(surface.request.test_profile, None, "with their logins");
    });
}

#[gpui::test]
fn an_open_allowed_on_its_own_conversation_does_not_load_it_again(cx: &mut TestAppContext) {
    let (shell, cx, _dir) = open_shell(cx, Prefs::default());
    fake_pages(&shell, cx);
    show_task(&shell, "t1", cx);
    let request = crate::data::browser_opens::OpenRequest {
        request_id: "r-1".into(),
        workspace_id: "t1".into(),
        session_id: "s-t1".into(),
        url: "https://vercel.com/dashboard".into(),
        ..Default::default()
    };
    shell.update_in(cx, |shell, window, cx| {
        shell.open_approved(request, window, cx);
        let view = shell.conversation.read(cx);
        assert!(view.data().is_some(), "still on screen");
        assert_eq!(view.shown_session().as_deref(), Some("s-t1"));
        assert!(shell.browser_open(), "at once, beside it");
    });
}
