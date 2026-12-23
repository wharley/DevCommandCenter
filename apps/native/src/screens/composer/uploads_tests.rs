//! A message whose files are still going to the task's machine.

use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::tests::{open, session};
use super::{Busy, Composer};
use crate::data::desktop_api::DesktopApi;
use crate::ui::text_area::{Chip, Part};

/// A desktop that says where the file is, as `state` holds, and keeps the
/// requests that are not about it.
fn desktop(state: Arc<Mutex<String>>) -> (u16, Arc<Mutex<Vec<(String, String)>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Arc<Mutex<Vec<(String, String)>>> = Default::default();
    let kept = seen.clone();
    std::thread::spawn(move || {
        while let Ok((mut stream, _)) = listener.accept() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request = String::new();
            reader.read_line(&mut request).unwrap();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if line == "\r\n" || line.is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let path = request.split(' ').nth(1).unwrap_or_default().to_string();
            let answer = if path == "/api/v1/machines/m-1/files" {
                state.lock().unwrap().clone()
            } else {
                kept.lock()
                    .unwrap()
                    .push((path, String::from_utf8(body).unwrap()));
                "{}".to_string()
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 X\r\ncontent-length: {}\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (port, seen)
}

fn going(file: &str, state: &str, more: &str) -> String {
    format!(
        r#"{{"files":[{{"file":"{file}","state":"{state}","sent":42000000,"total":128000000{more}}}]}}"#
    )
}

/// A composer on a machine's task, with a video and a few words in it.
fn attached<'a>(
    cx: &'a mut TestAppContext,
    port: u16,
    file: &str,
) -> (Entity<Composer>, &'a mut VisualTestContext) {
    let (composer, cx) = open(cx);
    composer.update_in(cx, |composer, window, cx| {
        composer.endpoint = Some(DesktopApi::new(port, "k").on_machine("m-1"));
        composer.set_session(session("a"), cx);
        composer.focus(window, cx);
        let parts = vec![
            Part::Text("olha ".into()),
            Part::Chip(Chip::File(file.into())),
        ];
        composer
            .input
            .update(cx, |input, cx| input.set_parts(parts, cx));
        composer.remember_draft(cx);
    });
    cx.run_until_parked();
    (composer, cx)
}

fn later(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
}

fn turns(seen: &Arc<Mutex<Vec<(String, String)>>>) -> Vec<String> {
    (seen.lock().unwrap().iter())
        .filter(|(path, _)| path.ends_with("/turns"))
        .map(|(_, body)| body.clone())
        .collect()
}

#[gpui::test]
fn a_message_waits_for_its_file_and_goes_by_itself(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("video.mov");
    std::fs::write(&file, "x").unwrap();
    let file = file.to_string_lossy().to_string();
    let state = Arc::new(Mutex::new(going(&file, "sending", "")));
    let (port, seen) = desktop(state.clone());
    let (composer, cx) = attached(cx, port, &file);
    composer.read_with(cx, |composer, cx| assert!(composer.can_send(cx)));
    cx.simulate_keystrokes("enter");
    later(cx);
    composer.read_with(cx, |composer, cx| {
        assert!(composer.waiting() && composer.going_as(Busy::Sending));
        assert!(!composer.can_send(cx), "not twice");
        assert!(composer.prompt(cx).starts_with("olha @"), "the text stays");
    });
    assert!(turns(&seen).is_empty());
    // The person goes to another conversation meanwhile, and writes there.
    composer.update(cx, |composer, cx| composer.set_session(session("b"), cx));
    cx.simulate_input("outra");
    *state.lock().unwrap() = going(&file, "there", r#","path":"/m/video.mov""#);
    later(cx);
    let sent = turns(&seen);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains("video.mov") && sent[0].contains("\"a\""));
    composer.update(cx, |composer, cx| {
        assert_eq!(composer.prompt(cx), "outra");
        assert_eq!(composer.busy, None);
        composer.set_session(session("a"), cx);
        assert_eq!(composer.prompt(cx), "", "its draft went with it");
    });
}

#[gpui::test]
fn writing_on_stops_the_wait(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("video.mov");
    std::fs::write(&file, "x").unwrap();
    let file = file.to_string_lossy().to_string();
    let state = Arc::new(Mutex::new(going(&file, "sending", "")));
    let (port, seen) = desktop(state.clone());
    let (composer, cx) = attached(cx, port, &file);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.simulate_input(" mais");
    composer.read_with(cx, |composer, _| assert!(!composer.waiting()));
    *state.lock().unwrap() = going(&file, "there", r#","path":"/m/video.mov""#);
    later(cx);
    assert!(turns(&seen).is_empty());
}

#[gpui::test]
fn a_file_that_cannot_go_holds_the_message_until_it_is_taken_out(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("aula.mov");
    std::fs::write(&file, "x").unwrap();
    let file = file.to_string_lossy().to_string();
    let state = Arc::new(Mutex::new(going(&file, "failed", r#","code":"no_space""#)));
    let (port, seen) = desktop(state);
    let (composer, cx) = attached(cx, port, &file);
    composer.read_with(cx, |composer, cx| {
        assert_eq!(composer.uploads.shown().len(), 1, "said at once");
        assert!(!composer.can_send(cx));
    });
    composer.update(cx, |composer, cx| composer.remove_file(&file, cx));
    cx.run_until_parked();
    composer.read_with(cx, |composer, cx| {
        assert!(composer.uploads.shown().is_empty());
        assert!(composer.can_send(cx));
    });
    let seen = seen.lock().unwrap();
    assert!(
        seen.iter().any(|(path, _)| path.ends_with("/files/cancel")),
        "{seen:?}"
    );
}

#[gpui::test]
fn a_file_moved_after_it_was_attached_still_holds_the_message(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("aula.mov");
    std::fs::write(&path, "x").unwrap();
    let file = path.to_string_lossy().to_string();
    let state = Arc::new(Mutex::new(going(
        &file,
        "failed",
        r#","code":"unreadable""#,
    )));
    let (port, _) = desktop(state);
    let (composer, cx) = attached(cx, port, &file);
    std::fs::remove_file(&path).unwrap();
    cx.simulate_input(" mais");
    later(cx);
    let held = |composer: &Composer, cx: &gpui::App| {
        assert_eq!(composer.uploads.shown().len(), 1);
        assert!(!composer.can_send(cx));
    };
    composer.read_with(cx, held);
    composer.update(cx, |composer, cx| {
        composer.set_session(session("b"), cx);
        composer.set_session(session("a"), cx);
    });
    later(cx);
    composer.read_with(cx, held);
}
